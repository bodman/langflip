//! `InputListener` built on a Quartz event tap.
//!
//! The tap runs on its own thread and only enqueues. It needs the Accessibility
//! permission: `run` waits until the user grants it, and removes the tap when it is
//! revoked, because an active tap without permission can stall all keyboard input.

use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use langflip_core::hotkey::{HotkeyDecision, HotkeyMatcher, HotkeySpec};
use langflip_core::key::{
    InjectedBy, InputEvent, KeyEvent, KeyKind, Modifiers, PhysicalKey, classify_key, scan,
};
use langflip_core::ports::{InputListener, ListenerShutdown};
use objc2_application_services::{
    AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFMachPort, CFRetained, CFRunLoop, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};

use crate::injector::LANGFLIP_INJECTED_MARKER;
use crate::keymap;
use crate::state::SharedState;

/// How often the tap thread checks for shutdown and for a revoked permission.
const HOUSEKEEPING_SECS: f64 = 1.0;

pub fn accessibility_granted() -> bool {
    // SAFETY: No preconditions.
    unsafe { AXIsProcessTrusted() }
}

/// Shows the system's Accessibility prompt if the permission is missing.
pub fn request_accessibility() -> bool {
    // SAFETY: The dictionary has the documented CFString key and CFBoolean value.
    unsafe {
        let options = CFDictionary::from_slices(
            &[kAXTrustedCheckOptionPrompt],
            &[CFBoolean::new(true)],
        );
        AXIsProcessTrustedWithOptions(Some(options.as_opaque()))
    }
}

/// Shutdown and live-config handle for the event tap thread.
#[derive(Clone, Default)]
pub struct MacShutdownHandle {
    stopped: Arc<AtomicBool>,
    pending_hotkey: Arc<Mutex<Option<HotkeySpec>>>,
}

impl MacShutdownHandle {
    /// Takes effect at the next key press.
    pub fn update_hotkey(&self, spec: HotkeySpec) {
        *self
            .pending_hotkey
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(spec);
    }
}

impl ListenerShutdown for MacShutdownHandle {
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

pub struct MacInputListener {
    state: Arc<SharedState>,
    max_callback_us: Arc<AtomicU64>,
}

impl MacInputListener {
    pub fn new(state: Arc<SharedState>, max_callback_us: Arc<AtomicU64>) -> Self {
        Self {
            state,
            max_callback_us,
        }
    }
}

struct TapContext {
    matcher: RefCell<HotkeyMatcher>,
    pending_hotkey: Arc<Mutex<Option<HotkeySpec>>>,
    tx: SyncSender<InputEvent>,
    overflow_flag: Arc<AtomicBool>,
    latest_seq: Arc<AtomicU64>,
    max_callback_us: Arc<AtomicU64>,
    state: Arc<SharedState>,
    tap: OnceCell<CFRetained<CFMachPort>>,
}

impl InputListener for MacInputListener {
    type Error = String;
    type Shutdown = MacShutdownHandle;

    fn run<F>(
        self,
        hotkey: HotkeySpec,
        tx: SyncSender<InputEvent>,
        overflow_flag: Arc<AtomicBool>,
        latest_seq: Arc<AtomicU64>,
        on_ready: F,
    ) -> Result<(), Self::Error>
    where
        F: FnOnce(Self::Shutdown),
    {
        let shutdown = MacShutdownHandle::default();
        on_ready(shutdown.clone());

        let mut hotkey = hotkey;
        while !shutdown.stopped.load(Ordering::SeqCst) {
            if accessibility_granted() {
                let context = TapContext {
                    matcher: RefCell::new(HotkeyMatcher::new(hotkey)),
                    pending_hotkey: shutdown.pending_hotkey.clone(),
                    tx: tx.clone(),
                    overflow_flag: overflow_flag.clone(),
                    latest_seq: latest_seq.clone(),
                    max_callback_us: self.max_callback_us.clone(),
                    state: self.state.clone(),
                    tap: OnceCell::new(),
                };
                run_tap(&context, &shutdown.stopped)?;
                hotkey = context.matcher.borrow().spec();
            }
            thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    }
}

/// Runs the tap until shutdown or until the permission is revoked.
fn run_tap(context: &TapContext, stopped: &AtomicBool) -> Result<(), String> {
    let mask = [
        CGEventType::KeyDown,
        CGEventType::KeyUp,
        CGEventType::FlagsChanged,
        CGEventType::LeftMouseDown,
        CGEventType::RightMouseDown,
        CGEventType::OtherMouseDown,
    ]
    .iter()
    .fold(0u64, |mask, ty| mask | (1 << ty.0));

    // SAFETY: `context` outlives the tap, which is invalidated before this returns, and
    // the callback only runs on this thread's run loop.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(tap_callback),
            ptr::from_ref(context).cast_mut().cast::<c_void>(),
        )
    };
    // Right after the permission is granted, creation can still fail; the caller retries.
    let Some(tap) = tap else {
        return Ok(());
    };
    let _ = context.tap.set(tap.clone());

    let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0)
        .ok_or("CFMachPortCreateRunLoopSource failed")?;
    let run_loop = CFRunLoop::current().ok_or("the event tap thread has no run loop")?;
    // SAFETY: Reading an immutable framework constant.
    let mode = unsafe { kCFRunLoopDefaultMode };
    run_loop.add_source(Some(&source), mode);
    context.state.set_tap_active(true);

    while !stopped.load(Ordering::SeqCst) && accessibility_granted() {
        CFRunLoop::run_in_mode(mode, HOUSEKEEPING_SECS, false);
    }

    context.state.set_tap_active(false);
    CGEvent::tap_enable(&tap, false);
    run_loop.remove_source(Some(&source), mode);
    tap.invalidate();
    Ok(())
}

unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    let start = Instant::now();
    // SAFETY: `user_info` is the `TapContext` that `run_tap` keeps alive.
    let context = unsafe { &*user_info.cast::<TapContext>() };
    // SAFETY: Quartz passes a valid event for the duration of the callback.
    let swallow = context.handle(event_type, unsafe { event.as_ref() });
    context
        .max_callback_us
        .fetch_max(start.elapsed().as_micros() as u64, Ordering::Relaxed);
    if swallow {
        ptr::null_mut()
    } else {
        event.as_ptr()
    }
}

impl TapContext {
    /// Returns `true` if the event must not reach the front app.
    fn handle(&self, event_type: CGEventType, event: &CGEvent) -> bool {
        match event_type {
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                // Keys may have been missed while the tap was off.
                self.enqueue_reset();
                if let Some(tap) = self.tap.get() {
                    CGEvent::tap_enable(tap, true);
                }
                false
            }
            CGEventType::LeftMouseDown
            | CGEventType::RightMouseDown
            | CGEventType::OtherMouseDown => {
                let seq = self.next_seq();
                self.enqueue(InputEvent::MouseClick {
                    focus_id: self.state.focus_id(),
                    seq,
                });
                false
            }
            CGEventType::KeyDown | CGEventType::KeyUp | CGEventType::FlagsChanged => {
                self.handle_key(event_type, event)
            }
            _ => false,
        }
    }

    fn handle_key(&self, event_type: CGEventType, event: &CGEvent) -> bool {
        let field = |field| CGEvent::integer_value_field(Some(event), field);
        if field(CGEventField::EventSourceUserData) == LANGFLIP_INJECTED_MARKER
            || self.state.recording_hotkey()
        {
            return false;
        }

        let flags = CGEvent::flags(Some(event)).0;
        let modifiers = keymap::modifiers_from_flags(flags);
        // Hardware events come from the window server, not from a process.
        let injected = if field(CGEventField::EventSourceUnixProcessID) == 0
            || cfg!(feature = "e2e-accept-injected")
        {
            InjectedBy::Physical
        } else {
            InjectedBy::External
        };
        let key = keymap::physical_key(field(CGEventField::KeyboardEventKeycode) as u16);

        if event_type == CGEventType::FlagsChanged {
            // Other modifiers are read from the flags of the next key press.
            if key == Some(scan::CAPS_LOCK) {
                self.enqueue_key_down(scan::CAPS_LOCK, modifiers, injected);
            }
            return false;
        }

        let Some(key) = key else {
            // An unmapped key (JIS, media) may type text that cannot be replayed.
            if event_type == CGEventType::KeyDown {
                self.enqueue_reset();
            }
            return false;
        };

        if event_type == CGEventType::KeyUp {
            return self.handle_key_up(key, modifiers, injected);
        }

        let mut matcher = self.matcher.borrow_mut();
        if let Ok(mut pending) = self.pending_hotkey.try_lock()
            && let Some(spec) = pending.take()
        {
            matcher.set_spec(spec);
        }

        if injected == InjectedBy::Physical {
            // Keep swallowing auto-repeat even if a hotkey modifier was released first.
            if matcher.is_held() && matcher.spec().key == key {
                return true;
            }
            // A repeat without a seen first press is the tail of a hotkey recording.
            let is_repeat = field(CGEventField::KeyboardEventAutorepeat) != 0;
            let decision = if is_repeat {
                HotkeyDecision::PassThrough
            } else {
                matcher.on_key_down(key, modifiers)
            };
            match decision {
                HotkeyDecision::SwallowRepeat => return true,
                HotkeyDecision::Trigger => {
                    // The trigger does not advance `latest_seq`; see `ConversionEngine`.
                    let seq = self.latest_seq.load(Ordering::SeqCst);
                    let event = self.key_event(key, modifiers, injected, seq);
                    self.enqueue(InputEvent::KeyDown(event));
                    return true;
                }
                HotkeyDecision::PassThrough => {}
            }
        }

        // fn/Globe with a printable key is a system shortcut, not text.
        if flags & keymap::FLAG_FN != 0 && classify_key(key, modifiers) == KeyKind::Printable {
            self.enqueue_reset();
        } else {
            self.enqueue_key_down(key, modifiers, injected);
        }
        false
    }

    fn handle_key_up(&self, key: PhysicalKey, modifiers: Modifiers, injected: InjectedBy) -> bool {
        let mut matcher = self.matcher.borrow_mut();
        let ends_trigger = injected == InjectedBy::Physical
            && matcher.is_held()
            && matcher.spec().key == key;
        matcher.on_key_up(key);
        let seq = self.latest_seq.load(Ordering::SeqCst);
        let event = self.key_event(key, modifiers, injected, seq);
        self.enqueue(InputEvent::KeyUp(event));
        ends_trigger
    }

    fn key_event(
        &self,
        key: PhysicalKey,
        modifiers: Modifiers,
        injected: InjectedBy,
        seq: u64,
    ) -> KeyEvent {
        KeyEvent {
            key,
            modifiers,
            injected,
            active_layout: self.state.layout(),
            focus_id: self.state.focus_id(),
            seq,
        }
    }

    fn next_seq(&self) -> u64 {
        self.latest_seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn enqueue_key_down(&self, key: PhysicalKey, modifiers: Modifiers, injected: InjectedBy) {
        let seq = self.next_seq();
        self.enqueue(InputEvent::KeyDown(
            self.key_event(key, modifiers, injected, seq),
        ));
    }

    /// Tells the engine that its buffer no longer matches the text on screen.
    fn enqueue_reset(&self) {
        let seq = self.next_seq();
        self.enqueue(InputEvent::QueueOverflow { seq });
    }

    fn enqueue(&self, event: InputEvent) {
        if let Err(TrySendError::Full(_)) = self.tx.try_send(event) {
            self.next_seq();
            self.overflow_flag.store(true, Ordering::SeqCst);
        }
    }
}
