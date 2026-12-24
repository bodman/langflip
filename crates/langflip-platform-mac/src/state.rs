//! State shared between the main thread, the event tap thread, and the worker.
//!
//! The event tap callback must never block typing, and the APIs that report the active
//! layout and app belong on the main thread. The main thread therefore publishes both
//! values here when macOS announces a change.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use langflip_core::layout::LayoutId;
use langflip_core::ports::FocusId;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSRunningApplication, NSWorkspace, NSWorkspaceApplicationKey,
    NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationSuspensionBehavior, NSObject,
    NSString,
};

use crate::sources;

pub struct SharedState {
    layout: Mutex<LayoutId>,
    front_pid: AtomicI32,
    tap_active: AtomicBool,
    recording_hotkey: AtomicBool,
}

impl SharedState {
    pub fn layout(&self) -> LayoutId {
        self.layout
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set_layout(&self, id: LayoutId) {
        *self.layout.lock().unwrap_or_else(PoisonError::into_inner) = id;
    }

    /// The app that receives typing, identified by process ID.
    pub fn focus_id(&self) -> FocusId {
        FocusId(u64::from(self.front_pid().unsigned_abs()))
    }

    pub fn front_pid(&self) -> i32 {
        self.front_pid.load(Ordering::SeqCst)
    }

    /// Whether the keyboard is being observed (requires the Accessibility permission).
    pub fn tap_active(&self) -> bool {
        self.tap_active.load(Ordering::SeqCst)
    }

    pub fn set_tap_active(&self, active: bool) {
        self.tap_active.store(active, Ordering::SeqCst);
    }

    /// While Settings records a hotkey, the event tap lets every key through to it,
    /// including the current hotkey.
    pub fn recording_hotkey(&self) -> bool {
        self.recording_hotkey.load(Ordering::SeqCst)
    }

    pub fn set_recording_hotkey(&self, recording: bool) {
        self.recording_hotkey.store(recording, Ordering::SeqCst);
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and there is no `Drop` impl.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Arc<SharedState>]
    struct ChangeObserver;

    impl ChangeObserver {
        #[unsafe(method(layoutChanged:))]
        fn layout_changed(&self, _notification: &NSNotification) {
            if let Some(id) = sources::current_layout_id(self.mtm()) {
                self.ivars().set_layout(id);
            }
        }

        #[unsafe(method(appActivated:))]
        fn app_activated(&self, notification: &NSNotification) {
            let app = notification
                .userInfo()
                .and_then(|info| info.objectForKey(unsafe { NSWorkspaceApplicationKey }))
                .and_then(|app| app.downcast::<NSRunningApplication>().ok());
            if let Some(app) = app {
                self.ivars()
                    .front_pid
                    .store(app.processIdentifier(), Ordering::SeqCst);
            }
        }
    }
);

/// Keeps [`SharedState`] current for as long as it lives.
pub struct StateObserver(Retained<ChangeObserver>);

impl StateObserver {
    pub fn install(mtm: MainThreadMarker) -> (Self, Arc<SharedState>) {
        let workspace = NSWorkspace::sharedWorkspace();
        let state = Arc::new(SharedState {
            layout: Mutex::new(
                sources::current_layout_id(mtm).unwrap_or_else(|| LayoutId::new("")),
            ),
            front_pid: AtomicI32::new(
                workspace
                    .frontmostApplication()
                    .map_or(0, |app| app.processIdentifier()),
            ),
            tap_active: AtomicBool::new(false),
            recording_hotkey: AtomicBool::new(false),
        });

        let observer = ChangeObserver::alloc(mtm).set_ivars(state.clone());
        let observer: Retained<ChangeObserver> = unsafe { msg_send![super(observer), init] };

        // SAFETY: The selectors exist on `ChangeObserver` and take an `NSNotification`.
        unsafe {
            // By default AppKit holds back distributed notifications while the app is
            // inactive, which for a menu bar app is nearly always.
            NSDistributedNotificationCenter::defaultCenter()
                .addObserver_selector_name_object_suspensionBehavior(
                    &observer,
                    sel!(layoutChanged:),
                    Some(&NSString::from_str(
                        "com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged",
                    )),
                    None,
                    NSNotificationSuspensionBehavior::DeliverImmediately,
                );
            workspace.notificationCenter().addObserver_selector_name_object(
                &observer,
                sel!(appActivated:),
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
            );
        }
        (Self(observer), state)
    }
}

impl Drop for StateObserver {
    fn drop(&mut self) {
        let observer: &AnyObject = &self.0;
        // SAFETY: Removing a registered observer.
        unsafe {
            NSDistributedNotificationCenter::defaultCenter().removeObserver(observer);
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .removeObserver(observer);
        }
    }
}
