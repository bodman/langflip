//! `InputInjector` that posts tagged Quartz keyboard events.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use langflip_core::ports::{InjectError, InjectionStep, InputInjector};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};

use crate::keymap;
use crate::sources::LayoutTable;
use crate::state::SharedState;

/// `EventSourceUserData` value that tags every event LangFlip posts.
pub const LANGFLIP_INJECTED_MARKER: i64 = 0x4C46_4C50;

/// Lets the front app notice the new layout before the first Backspace arrives.
const POST_SWITCH_SETTLE_MS: u64 = 15;

pub struct MacInputInjector {
    table: Arc<LayoutTable>,
    state: Arc<SharedState>,
}

impl MacInputInjector {
    pub fn new(table: Arc<LayoutTable>, state: Arc<SharedState>) -> Self {
        Self { table, state }
    }
}

impl InputInjector for MacInputInjector {
    fn execute_steps(&mut self, steps: &[InjectionStep]) -> Result<(), InjectError> {
        if steps.is_empty() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POST_SWITCH_SETTLE_MS));

        // A private source, so held hotkey modifiers do not leak into the replay.
        let source = CGEventSource::new(CGEventSourceStateID::Private)
            .ok_or_else(|| InjectError::OsError("CGEventSourceCreate failed".into()))?;
        let session = CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState);
        let caps = session.contains(CGEventFlags::MaskAlphaShift);
        let layout = self.state.layout();
        let mut dead_state = 0u32;

        for step in steps {
            match *step {
                // Each posted event carries its own modifier flags, so held modifiers
                // need neither masking nor releasing.
                InjectionStep::MaskKey | InjectionStep::ReleaseModifier(_) => {}
                InjectionStep::DelayMs(ms) => thread::sleep(Duration::from_millis(ms)),
                InjectionStep::KeyTap { key, shift } => {
                    let code = keymap::keycode(key).ok_or_else(|| {
                        InjectError::OsError("key has no macOS virtual key code".into())
                    })?;
                    // Attach the text explicitly: an app that has not yet processed the
                    // layout switch would otherwise type it in the old language. Dead-key
                    // sequences are left to the app, which composes them itself.
                    let was_composing = dead_state != 0;
                    let text = self
                        .table
                        .translate(&layout, code, shift, caps, &mut dead_state)
                        .filter(|units| {
                            !was_composing
                                && dead_state == 0
                                && !units.is_empty()
                                && units.iter().all(|&u| u >= 0x20 && u != 0x7F)
                        });
                    let mut flags = 0;
                    if shift {
                        flags |= keymap::FLAG_SHIFT | keymap::DEV_LEFT_SHIFT;
                    }
                    if caps {
                        flags |= keymap::FLAG_CAPS_LOCK;
                    }
                    for key_down in [true, false] {
                        post_key(&source, code, key_down, flags, text.as_deref())?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn post_key(
    source: &CGEventSource,
    code: u16,
    key_down: bool,
    flags: u64,
    text: Option<&[u16]>,
) -> Result<(), InjectError> {
    let event = CGEvent::new_keyboard_event(Some(source), code, key_down)
        .ok_or_else(|| InjectError::OsError("CGEventCreateKeyboardEvent failed".into()))?;
    let event = Some(&*event);
    CGEvent::set_flags(event, CGEventFlags(flags));
    CGEvent::set_integer_value_field(
        event,
        CGEventField::EventSourceUserData,
        LANGFLIP_INJECTED_MARKER,
    );
    if let Some(units) = text {
        // SAFETY: The pointer and length describe a live UTF-16 slice.
        unsafe { CGEvent::keyboard_set_unicode_string(event, units.len() as _, units.as_ptr()) };
    }
    CGEvent::post(CGEventTapLocation::SessionEventTap, event);
    Ok(())
}
