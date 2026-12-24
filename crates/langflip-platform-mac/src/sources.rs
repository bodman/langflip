//! Text Input Sources (HIToolbox) and `UCKeyTranslate` bindings, and the table of
//! enabled keyboard layouts.
//!
//! Text Input Sources calls assert that they run on the main thread, so every function
//! that makes one takes a [`MainThreadMarker`].

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;

use langflip_core::key::{BufferedKeystroke, KeyKind, Modifiers, classify_key};
use langflip_core::layout::{InstalledLayout, LayoutId};
use objc2::MainThreadMarker;
use objc2_core_foundation::{CFArray, CFData, CFDictionary, CFRetained, CFString, CFType};

use crate::keymap;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyInputSourceID: &'static CFString;
    static kTISPropertyLocalizedName: &'static CFString;
    static kTISPropertyInputSourceLanguages: &'static CFString;
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;

    fn TISCopyCurrentKeyboardInputSource() -> Option<NonNull<CFType>>;
    fn TISCreateInputSourceList(
        properties: Option<&CFDictionary>,
        include_all_installed: u8,
    ) -> Option<NonNull<CFArray>>;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const c_void;
    fn TISSelectInputSource(source: &CFType) -> i32;
    fn LMGetKbdType() -> u8;
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn UCKeyTranslate(
        layout: *const c_void,
        virtual_key_code: u16,
        key_action: u16,
        modifier_key_state: u32,
        keyboard_type: u32,
        options: u32,
        dead_key_state: *mut u32,
        max_length: usize,
        actual_length: *mut usize,
        output: *mut u16,
    ) -> i32;
}

const KEY_ACTION_DOWN: u16 = 0;
// Carbon `shiftKey` and `alphaLock`, shifted right by 8 as `UCKeyTranslate` expects.
const UC_SHIFT: u32 = 0x02;
const UC_CAPS_LOCK: u32 = 0x04;

/// A `TISInputSourceRef` that is only dereferenced on the main thread.
struct InputSource(CFRetained<CFType>);

// SAFETY: CF reference counting is atomic, and `select` is the only access after
// construction and requires a `MainThreadMarker`.
unsafe impl Send for InputSource {}
unsafe impl Sync for InputSource {}

/// Copy of a layout's `uchr` data (`u32` elements for its 4-byte alignment).
struct KeyLayoutData(Vec<u32>);

impl KeyLayoutData {
    fn from_bytes(bytes: &[u8]) -> Self {
        Self(
            bytes
                .chunks(4)
                .map(|chunk| {
                    let mut word = [0u8; 4];
                    word[..chunk.len()].copy_from_slice(chunk);
                    u32::from_ne_bytes(word)
                })
                .collect(),
        )
    }

    fn translate(&self, keycode: u16, shift: bool, caps: bool, dead_state: &mut u32) -> Vec<u16> {
        let mut output = [0u16; 8];
        let mut length = 0usize;
        let modifiers = if shift { UC_SHIFT } else { 0 } | if caps { UC_CAPS_LOCK } else { 0 };
        // SAFETY: `self.0` is a complete, aligned `uchr` resource, and the output
        // pointers match the given capacity.
        let status = unsafe {
            UCKeyTranslate(
                self.0.as_ptr().cast(),
                keycode,
                KEY_ACTION_DOWN,
                modifiers,
                u32::from(LMGetKbdType()),
                0,
                dead_state,
                output.len(),
                &mut length,
                output.as_mut_ptr(),
            )
        };
        if status != 0 {
            return Vec::new();
        }
        output[..length.min(output.len())].to_vec()
    }

    fn reverse_map(&self) -> HashMap<char, BufferedKeystroke> {
        let modifiers = Modifiers {
            num_lock: true,
            ..Modifiers::default()
        };
        let mut map = HashMap::new();
        for shift in [false, true] {
            for (code, key) in keymap::all_keys() {
                if classify_key(key, modifiers) != KeyKind::Printable {
                    continue;
                }
                let mut dead_state = 0;
                let units = self.translate(code, shift, false, &mut dead_state);
                if dead_state != 0 {
                    continue;
                }
                let mut chars = char::decode_utf16(units);
                if let (Some(Ok(ch)), None) = (chars.next(), chars.next())
                    && !ch.is_control()
                {
                    map.entry(ch).or_insert(BufferedKeystroke { key, shift });
                }
            }
        }
        map
    }
}

struct Layout {
    installed: InstalledLayout,
    source: InputSource,
    data: KeyLayoutData,
    reverse: HashMap<char, BufferedKeystroke>,
}

/// Keyboard layouts that were enabled in System Settings when LangFlip started.
pub struct LayoutTable {
    layouts: Vec<Layout>,
}

impl LayoutTable {
    /// Input methods (Pinyin, Kotoeri, ...) are left out: they have no key layout data,
    /// so physical keys cannot be replayed through them.
    pub fn load(_mtm: MainThreadMarker) -> Self {
        // SAFETY: On the main thread; "Create" returns an owned array of input sources.
        let sources = unsafe {
            TISCreateInputSourceList(None, 0)
                .map(|list| CFRetained::from_raw(list).cast_unchecked_array())
        };
        let mut layouts: Vec<Layout> = Vec::new();
        for source in sources.iter().flat_map(|list| list.iter()) {
            let Some(id) = string_property(&source, unsafe { kTISPropertyInputSourceID }) else {
                continue;
            };
            let Some(data) = layout_data(&source) else {
                continue;
            };
            let name = string_property(&source, unsafe { kTISPropertyLocalizedName })
                .unwrap_or_else(|| id.clone());
            layouts.push(Layout {
                installed: InstalledLayout {
                    id: LayoutId::new(&id),
                    language_tag: primary_language(&source),
                    display_name: name,
                },
                reverse: data.reverse_map(),
                data,
                source: InputSource(source),
            });
        }

        // Show the ID when two layouts share a name.
        let names: Vec<String> = layouts
            .iter()
            .map(|l| l.installed.display_name.clone())
            .collect();
        for layout in &mut layouts {
            let name = &mut layout.installed.display_name;
            if names.iter().filter(|other| *other == name).count() > 1 {
                *name = format!("{name} ({})", layout.installed.id);
            }
        }
        Self { layouts }
    }

    fn find(&self, id: &LayoutId) -> Option<&Layout> {
        self.layouts.iter().find(|l| &l.installed.id == id)
    }

    pub fn installed(&self) -> Vec<InstalledLayout> {
        self.layouts.iter().map(|l| l.installed.clone()).collect()
    }

    /// Asks macOS to switch. `None` if `id` is unknown, otherwise the `OSStatus`.
    pub fn select(&self, id: &LayoutId, _mtm: MainThreadMarker) -> Option<i32> {
        let layout = self.find(id)?;
        // SAFETY: On the main thread with a valid input source.
        Some(unsafe { TISSelectInputSource(&layout.source.0) })
    }

    /// UTF-16 text that `keycode` types under layout `id`; empty for a pending dead key.
    pub fn translate(
        &self,
        id: &LayoutId,
        keycode: u16,
        shift: bool,
        caps: bool,
        dead_state: &mut u32,
    ) -> Option<Vec<u16>> {
        Some(
            self.find(id)?
                .data
                .translate(keycode, shift, caps, dead_state),
        )
    }

    pub fn text_to_keystrokes(&self, text: &str, id: &LayoutId) -> Option<Vec<BufferedKeystroke>> {
        let reverse = &self.find(id)?.reverse;
        text.chars().map(|ch| reverse.get(&ch).copied()).collect()
    }
}

/// ID of the active input source, which may be an input method outside [`LayoutTable`].
pub fn current_layout_id(_mtm: MainThreadMarker) -> Option<LayoutId> {
    // SAFETY: On the main thread; "Copy" returns an owned reference.
    let source = unsafe { CFRetained::from_raw(TISCopyCurrentKeyboardInputSource()?) };
    string_property(&source, unsafe { kTISPropertyInputSourceID }).map(LayoutId::new)
}

/// Reads an unowned property that is retained for the caller.
fn property(source: &CFType, key: &CFString) -> Option<CFRetained<CFType>> {
    // SAFETY: Callers are on the main thread. "Get" returns a borrowed CF object or null.
    unsafe {
        let value = TISGetInputSourceProperty(source, key);
        Some(CFRetained::retain(NonNull::new(
            value.cast_mut().cast::<CFType>(),
        )?))
    }
}

fn string_property(source: &CFType, key: &CFString) -> Option<String> {
    let value = property(source, key)?.downcast::<CFString>().ok()?;
    Some(value.to_string())
}

fn primary_language(source: &CFType) -> Option<String> {
    let languages = property(source, unsafe { kTISPropertyInputSourceLanguages })?
        .downcast::<CFArray>()
        .ok()?
        .cast_unchecked_array();
    let first = languages.get(0)?.downcast::<CFString>().ok()?;
    Some(first.to_string())
}

fn layout_data(source: &CFType) -> Option<KeyLayoutData> {
    let data = property(source, unsafe { kTISPropertyUnicodeKeyLayoutData })?
        .downcast::<CFData>()
        .ok()?;
    (!data.is_empty()).then(|| KeyLayoutData::from_bytes(&data.to_vec()))
}

trait CastArray {
    fn cast_unchecked_array(self) -> CFRetained<CFArray<CFType>>;
}

impl CastArray for CFRetained<CFArray> {
    fn cast_unchecked_array(self) -> CFRetained<CFArray<CFType>> {
        // SAFETY: Text Input Sources arrays hold only CF objects.
        unsafe { CFRetained::cast_unchecked(self) }
    }
}

