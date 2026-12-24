//! `FocusObserver` built on the Accessibility API.
//!
//! The empty-buffer fallback reads the current line directly from the focused control,
//! so unlike the Windows adapter it never touches the clipboard.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::Arc;

use langflip_core::ports::{ControlKind, FallbackText, FocusContext, FocusObserver};
use objc2_app_kit::NSRunningApplication;
use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFRange, CFRetained, CFString, CFType};

use crate::state::SharedState;
use crate::text::line_before_caret;

/// Upper bound for one Accessibility call to an unresponsive app.
const AX_TIMEOUT_SECS: f32 = 0.25;

/// Terminals expose their whole screen as one text area, prompt included.
const TERMINAL_BUNDLE_IDS: &[&str] = &[
    "co.zeit.hyper",
    "com.apple.Terminal",
    "com.github.wez.wezterm",
    "com.googlecode.iterm2",
    "com.mitchellh.ghostty",
    "dev.warp.Warp-Stable",
    "net.kovidgoyal.kitty",
    "org.alacritty",
];

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

pub struct MacFocusObserver {
    state: Arc<SharedState>,
    /// Where to put the caret back if a conversion is aborted after the line was selected.
    restore: RefCell<Option<(CFRetained<AXUIElement>, CFRange)>>,
}

impl MacFocusObserver {
    pub fn new(state: Arc<SharedState>) -> Self {
        Self {
            state,
            restore: RefCell::new(None),
        }
    }

    fn focused_element(&self) -> Option<CFRetained<AXUIElement>> {
        // SAFETY: Plain constructors; an invalid pid only makes later calls fail.
        let (system, app) = unsafe {
            (
                AXUIElement::new_system_wide(),
                AXUIElement::new_application(self.state.front_pid()),
            )
        };
        // Set on the system-wide element, the timeout applies to every element.
        // SAFETY: Valid element.
        let _ = unsafe { system.set_messaging_timeout(AX_TIMEOUT_SECS) };
        [system, app].iter().find_map(|root| {
            attribute(root, "AXFocusedUIElement")?
                .downcast::<AXUIElement>()
                .ok()
        })
    }

    fn is_terminal(&self) -> bool {
        NSRunningApplication::runningApplicationWithProcessIdentifier(self.state.front_pid())
            .and_then(|app| app.bundleIdentifier())
            .is_some_and(|id| {
                let id = id.to_string();
                TERMINAL_BUNDLE_IDS.iter().any(|t| t.eq_ignore_ascii_case(&id))
            })
    }
}

impl FocusObserver for MacFocusObserver {
    fn current_focus(&self) -> FocusContext {
        FocusContext {
            focus_id: self.state.focus_id(),
            element_id: None,
            control_kind: ControlKind::Unknown,
        }
    }

    fn has_active_selection(&self) -> bool {
        self.focused_element()
            .and_then(|element| selected_range(&element))
            .is_some_and(|range| range.length > 0)
    }

    fn read_line_before_caret(&self, max_len: usize) -> Option<FallbackText> {
        self.restore.replace(None);
        // SAFETY: No preconditions.
        if unsafe { IsSecureEventInputEnabled() } != 0 || self.is_terminal() {
            return None;
        }
        let element = self.focused_element()?;
        if !is_plain_text_input(&element) {
            return None;
        }

        let original = selected_range(&element)?;
        if original.length > 0 {
            let text = string_attribute(&element, "AXSelectedText")?;
            line_before_caret(&text, true, max_len).filter(|line| *line == text)?;
            self.restore.replace(Some((element, original)));
            return Some(FallbackText {
                text,
                replaces_selection: true,
            });
        }

        // One UTF-16 unit more than the limit is enough to recognize an overlong line.
        let caret = original.location;
        let window_start = (caret - max_len as isize - 1).max(0);
        let window = string_for_range(
            &element,
            CFRange {
                location: window_start,
                length: caret - window_start,
            },
        )?;
        let line = line_before_caret(&window, window_start == 0, max_len)?;
        let length = line.encode_utf16().count() as isize;
        let line_range = CFRange {
            location: caret - length,
            length,
        };

        // Select the line and read it back. Apps whose offsets do not match their text
        // fail this check, and nothing gets erased.
        let selected = set_selected_range(&element, line_range)
            && string_attribute(&element, "AXSelectedText").as_deref() == Some(line);
        if !selected {
            set_selected_range(&element, original);
            return None;
        }
        self.restore.replace(Some((element, original)));
        Some(FallbackText {
            text: line.to_owned(),
            replaces_selection: true,
        })
    }

    fn clear_fallback_selection(&self) {
        if let Some((element, original)) = self.restore.take() {
            set_selected_range(&element, original);
        }
    }
}

fn is_plain_text_input(element: &AXUIElement) -> bool {
    let is_text = matches!(
        string_attribute(element, "AXRole").as_deref(),
        Some("AXTextField" | "AXTextArea" | "AXComboBox")
    );
    let is_password =
        string_attribute(element, "AXSubrole").as_deref() == Some("AXSecureTextField");
    is_text && !is_password && is_settable(element, "AXValue")
}

fn is_settable(element: &AXUIElement, name: &'static str) -> bool {
    let mut settable = 0;
    // SAFETY: The out pointer is valid for the call.
    let status = unsafe {
        element.is_attribute_settable(
            &CFString::from_static_str(name),
            NonNull::from(&mut settable),
        )
    };
    status == AXError::Success && settable != 0
}

fn attribute(element: &AXUIElement, name: &'static str) -> Option<CFRetained<CFType>> {
    let mut value: *const CFType = ptr::null();
    // SAFETY: The out pointer is valid for the call.
    let status = unsafe {
        element.copy_attribute_value(&CFString::from_static_str(name), NonNull::from(&mut value))
    };
    owned(status, value)
}

/// Takes ownership of the result of an Accessibility "Copy" function.
fn owned(status: AXError, value: *const CFType) -> Option<CFRetained<CFType>> {
    if status != AXError::Success {
        return None;
    }
    // SAFETY: On success, "Copy" functions return an owned reference.
    NonNull::new(value.cast_mut()).map(|value| unsafe { CFRetained::from_raw(value) })
}

fn string_attribute(element: &AXUIElement, name: &'static str) -> Option<String> {
    let value = attribute(element, name)?.downcast::<CFString>().ok()?;
    Some(value.to_string())
}

fn string_for_range(element: &AXUIElement, range: CFRange) -> Option<String> {
    let parameter = range_value(range)?;
    let mut value: *const CFType = ptr::null();
    // SAFETY: The parameter has the documented type; the out pointer is valid.
    let status = unsafe {
        element.copy_parameterized_attribute_value(
            &CFString::from_static_str("AXStringForRange"),
            &parameter,
            NonNull::from(&mut value),
        )
    };
    let text = owned(status, value)?.downcast::<CFString>().ok()?;
    Some(text.to_string())
}

fn selected_range(element: &AXUIElement) -> Option<CFRange> {
    let value = attribute(element, "AXSelectedTextRange")?
        .downcast::<AXValue>()
        .ok()?;
    let mut range = CFRange {
        location: 0,
        length: 0,
    };
    // SAFETY: The buffer is a `CFRange`; the call fails for values of another type.
    let is_range = unsafe {
        value.value(
            AXValueType::CFRange,
            NonNull::from(&mut range).cast::<c_void>(),
        )
    };
    is_range.then_some(range)
}

fn set_selected_range(element: &AXUIElement, range: CFRange) -> bool {
    let Some(value) = range_value(range) else {
        return false;
    };
    // SAFETY: `AXSelectedTextRange` takes a `CFRange` value.
    let status = unsafe {
        element.set_attribute_value(&CFString::from_static_str("AXSelectedTextRange"), &value)
    };
    status == AXError::Success
}

fn range_value(mut range: CFRange) -> Option<CFRetained<AXValue>> {
    // SAFETY: The pointer refers to a `CFRange`, as the type tag says.
    unsafe {
        AXValue::new(
            AXValueType::CFRange,
            NonNull::from(&mut range).cast::<c_void>(),
        )
    }
}
