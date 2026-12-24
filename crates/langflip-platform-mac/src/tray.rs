//! Menu bar item and Settings window (AppKit).

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use block2::RcBlock;
use langflip_core::hotkey::HotkeySpec;
use langflip_core::layout::{LayoutId, LayoutPair};
use langflip_core::ports::{SettingsSnapshot, TrayHost};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, Message, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSBackingStoreType, NSButton,
    NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventMask, NSEventType, NSImage, NSMenu, NSMenuDelegate, NSMenuItem,
    NSPopUpButton, NSStatusBar, NSStatusItem, NSTextField, NSVariableStatusItemLength, NSView,
    NSWindow, NSWindowDelegate, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string};

use crate::keymap;
use crate::shortcut::{Recorded, held_label, hotkey_label, record};
use crate::state::SharedState;

const ACCESSIBILITY_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";

type SaveHandler = Box<dyn FnMut(LayoutPair, HotkeySpec, bool) -> Result<(), String>>;
type ExitHandler = Box<dyn FnOnce()>;

struct SettingsWindow {
    window: Retained<NSWindow>,
    primary: Retained<NSPopUpButton>,
    secondary: Retained<NSPopUpButton>,
    hotkey: Retained<NSButton>,
    auto_start: Retained<NSButton>,
}

struct ControllerIvars {
    state: Arc<SharedState>,
    settings: RefCell<SettingsSnapshot>,
    on_save: RefCell<SaveHandler>,
    on_exit: RefCell<Option<ExitHandler>>,
    status_item: OnceCell<Retained<NSStatusItem>>,
    permission_item: OnceCell<Retained<NSMenuItem>>,
    window: OnceCell<SettingsWindow>,
    /// Hotkey shown in the window, saved only when the user clicks Save.
    chosen_hotkey: Cell<HotkeySpec>,
    /// Event monitor that is installed while a hotkey is being recorded.
    recorder: RefCell<Option<Retained<AnyObject>>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and there is no `Drop` impl.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ControllerIvars]
    struct MenuController;

    unsafe impl NSObjectProtocol for MenuController {}

    unsafe impl NSApplicationDelegate for MenuController {
        /// Opening the running app again shows Settings, because the menu bar item can be
        /// hidden behind the camera housing when the menu bar is full.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _has_visible_windows: bool) -> bool {
            self.show_settings();
            false
        }
    }

    unsafe impl NSWindowDelegate for MenuController {
        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            self.stop_recording();
        }
    }

    unsafe impl NSMenuDelegate for MenuController {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            if let Some(item) = self.ivars().permission_item.get() {
                item.setHidden(self.ivars().state.tap_active());
            }
        }
    }

    impl MenuController {
        #[unsafe(method(openPermission:))]
        fn open_permission(&self, _sender: Option<&NSObject>) {
            if let Some(url) = NSURL::URLWithString(&NSString::from_str(ACCESSIBILITY_SETTINGS_URL))
            {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&NSObject>) {
            self.show_settings();
        }

        #[unsafe(method(recordHotkey:))]
        fn record_hotkey(&self, _sender: Option<&NSObject>) {
            if self.ivars().recorder.borrow().is_some() {
                self.stop_recording();
            } else {
                self.start_recording();
            }
        }

        #[unsafe(method(saveSettings:))]
        fn save_settings(&self, _sender: Option<&NSObject>) {
            self.stop_recording();
            let Some(settings) = self.ivars().window.get() else {
                return;
            };
            match self.try_save(settings) {
                Ok(()) => settings.window.close(),
                Err(message) => {
                    let alert = NSAlert::new(self.mtm());
                    alert.setMessageText(ns_string!("Settings were not saved"));
                    alert.setInformativeText(&NSString::from_str(&message));
                    alert.runModal();
                }
            }
        }

        #[unsafe(method(cancelSettings:))]
        fn cancel_settings(&self, _sender: Option<&NSObject>) {
            if let Some(settings) = self.ivars().window.get() {
                settings.window.close();
            }
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&NSObject>) {
            if let Some(on_exit) = self.ivars().on_exit.take() {
                on_exit();
            }
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }
    }
);

impl MenuController {
    fn show_settings(&self) {
        let settings = self.ivars().window.get_or_init(|| self.build_window());
        // Keep unsaved edits if the window is already open.
        if !settings.window.isVisible() {
            self.fill_window(settings);
            settings.window.center();
        }
        #[allow(deprecated)] // `activate` needs macOS 14.
        NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
        settings.window.makeKeyAndOrderFront(None);
    }

    fn start_recording(&self) {
        let controller = self.retain();
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit passes a valid event for the duration of the call.
            controller.handle_recorded_event(unsafe { event.as_ref() });
            ptr::null_mut()
        });
        // SAFETY: The handler returns null, which discards the event.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown | NSEventMask::FlagsChanged,
                &handler,
            )
        };
        if monitor.is_some() {
            self.ivars().recorder.replace(monitor);
            self.ivars().state.set_recording_hotkey(true);
            self.set_hotkey_title("Press the new hotkey…");
        }
    }

    /// Ends recording, if active, and shows the chosen hotkey.
    fn stop_recording(&self) {
        let Some(monitor) = self.ivars().recorder.take() else {
            return;
        };
        // SAFETY: `monitor` came from `addLocalMonitorForEventsMatchingMask_handler`.
        unsafe { NSEvent::removeMonitor(&monitor) };
        self.ivars().state.set_recording_hotkey(false);
        self.set_hotkey_title(&hotkey_label(self.ivars().chosen_hotkey.get()));
    }

    fn handle_recorded_event(&self, event: &NSEvent) {
        let flags = event.modifierFlags().0 as u64;
        if event.r#type() == NSEventType::FlagsChanged {
            let held = held_label(keymap::modifiers_from_flags(flags));
            if held.is_empty() {
                self.set_hotkey_title("Press the new hotkey…");
            } else {
                self.set_hotkey_title(&format!("{held}…"));
            }
            return;
        }
        match record(event.keyCode(), flags) {
            Recorded::Hotkey(hotkey) => {
                self.ivars().chosen_hotkey.set(hotkey);
                self.stop_recording();
            }
            Recorded::Cancelled => self.stop_recording(),
            Recorded::Rejected(reason) => self.set_hotkey_title(reason),
        }
    }

    fn set_hotkey_title(&self, title: &str) {
        if let Some(settings) = self.ivars().window.get() {
            settings.hotkey.setTitle(&NSString::from_str(title));
        }
    }

    fn build_menu(&self) {
        let mtm = self.mtm();
        let menu = NSMenu::new(mtm);
        menu.setDelegate(Some(ProtocolObject::from_ref(self)));

        let permission = self.menu_item("Allow Accessibility Access…", sel!(openPermission:), "");
        menu.addItem(&permission);
        menu.addItem(&self.menu_item("Settings…", sel!(openSettings:), ","));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&self.menu_item("Quit LangFlip", sel!(quit:), "q"));

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                ns_string!("arrow.left.arrow.right"),
                Some(ns_string!("LangFlip")),
            );
            match image {
                Some(image) => {
                    image.setTemplate(true);
                    button.setImage(Some(&image));
                }
                None => button.setTitle(ns_string!("⇄")),
            }
        }
        item.setMenu(Some(&menu));
        let _ = self.ivars().permission_item.set(permission);
        let _ = self.ivars().status_item.set(item);
    }

    fn menu_item(&self, title: &str, action: Sel, key: &str) -> Retained<NSMenuItem> {
        // SAFETY: `action` is implemented by `self`, which lives until the app exits.
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm()),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            );
            item.setTarget(Some(self));
            item
        }
    }

    fn build_window(&self) -> SettingsWindow {
        const WIDTH: f64 = 400.0;
        const HEIGHT: f64 = 218.0;
        const LABEL_X: f64 = 20.0;
        const LABEL_WIDTH: f64 = 100.0;
        const FIELD_X: f64 = 128.0;
        const FIELD_WIDTH: f64 = WIDTH - FIELD_X - 20.0;

        let mtm = self.mtm();
        // SAFETY: `releasedWhenClosed` is turned off because `Retained` owns the window.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(0.0, 0.0, WIDTH, HEIGHT),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(ns_string!("LangFlip Settings"));
        let content = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, WIDTH, HEIGHT));

        let label = |text: &str, y: f64| {
            let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            label.setFrame(rect(LABEL_X, y, LABEL_WIDTH, 18.0));
            content.addSubview(&label);
        };
        let popup = |title: &str, y: f64| {
            label(title, y + 4.0);
            let popup = NSPopUpButton::initWithFrame_pullsDown(
                NSPopUpButton::alloc(mtm),
                rect(FIELD_X, y, FIELD_WIDTH, 26.0),
                false,
            );
            content.addSubview(&popup);
            popup
        };
        let checkbox = |label: &str, x: f64, y: f64, width: f64| {
            // SAFETY: No target or action.
            let button = unsafe {
                NSButton::checkboxWithTitle_target_action(
                    &NSString::from_str(label),
                    None,
                    None,
                    mtm,
                )
            };
            button.setFrame(rect(x, y, width, 20.0));
            content.addSubview(&button);
            button
        };
        let push_button = |label: &str, action: Sel, key: &str, x: f64, y: f64, width: f64| {
            // SAFETY: `action` is implemented by `self`, which lives until the app exits.
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(label),
                    Some(self),
                    Some(action),
                    mtm,
                )
            };
            button.setKeyEquivalent(&NSString::from_str(key));
            button.setFrame(rect(x, y, width, 32.0));
            content.addSubview(&button);
            button
        };

        let primary = popup("Language 1", 172.0);
        let secondary = popup("Language 2", 138.0);
        label("Hotkey", 101.0);
        // Push buttons draw inside their frame, so widen it to line up with the menus.
        let hotkey = push_button(
            "",
            sel!(recordHotkey:),
            "",
            FIELD_X - 4.0,
            94.0,
            FIELD_WIDTH + 8.0,
        );
        hotkey.setToolTip(Some(ns_string!("Click, then press the keys you want to use")));
        let auto_start = checkbox("Start at login", FIELD_X, 56.0, FIELD_WIDTH);
        push_button("Cancel", sel!(cancelSettings:), "\u{1b}", WIDTH - 204.0, 14.0, 90.0);
        push_button("Quit LangFlip", sel!(quit:), "", 14.0, 14.0, 120.0);
        push_button("Save", sel!(saveSettings:), "\r", WIDTH - 108.0, 14.0, 90.0);

        let settings = self.ivars().settings.borrow();
        for popup in [&primary, &secondary] {
            for layout in &settings.installed_layouts {
                popup.addItemWithTitle(&NSString::from_str(&layout.display_name));
            }
        }

        window.setContentView(Some(&content));
        window.setDelegate(Some(ProtocolObject::from_ref(self)));
        SettingsWindow {
            window,
            primary,
            secondary,
            hotkey,
            auto_start,
        }
    }

    fn fill_window(&self, window: &SettingsWindow) {
        let settings = self.ivars().settings.borrow();
        let layout_index = |id: &LayoutId| {
            settings
                .installed_layouts
                .iter()
                .position(|l| &l.id == id)
                .map_or(-1, |i| i as isize)
        };
        window
            .primary
            .selectItemAtIndex(layout_index(&settings.layouts.primary));
        window
            .secondary
            .selectItemAtIndex(layout_index(&settings.layouts.secondary));
        self.ivars().chosen_hotkey.set(settings.hotkey);
        window
            .hotkey
            .setTitle(&NSString::from_str(&hotkey_label(settings.hotkey)));
        set_checked(&window.auto_start, settings.auto_start);
    }

    fn try_save(&self, window: &SettingsWindow) -> Result<(), String> {
        let mut settings = self.ivars().settings.borrow_mut();
        let selected_layout = |popup: &NSPopUpButton| {
            usize::try_from(popup.indexOfSelectedItem())
                .ok()
                .and_then(|i| settings.installed_layouts.get(i))
                .map(|l| l.id.clone())
                .ok_or("Choose two languages. Add missing ones in System Settings > Keyboard, then restart LangFlip.")
        };
        let layouts = LayoutPair {
            primary: selected_layout(&window.primary)?,
            secondary: selected_layout(&window.secondary)?,
        };
        if layouts.primary == layouts.secondary {
            return Err("Choose two different languages.".into());
        }

        let hotkey = self.ivars().chosen_hotkey.get();
        let auto_start = is_checked(&window.auto_start);
        (self.ivars().on_save.borrow_mut())(layouts.clone(), hotkey, auto_start)?;
        settings.layouts = layouts;
        settings.hotkey = hotkey;
        settings.auto_start = auto_start;
        Ok(())
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn is_checked(button: &NSButton) -> bool {
    button.state() == NSControlStateValueOn
}

fn set_checked(button: &NSButton, checked: bool) {
    button.setState(if checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
}

/// Runs the AppKit event loop. `run` must be called on the main thread; choosing Quit
/// ends the process after `on_exit`, so `run` normally does not return.
pub struct MacTrayHost {
    state: Arc<SharedState>,
}

impl MacTrayHost {
    pub fn new(state: Arc<SharedState>) -> Self {
        Self { state }
    }
}

impl TrayHost for MacTrayHost {
    type Error = String;

    fn run<S, E>(self, initial: SettingsSnapshot, on_save: S, on_exit: E) -> Result<(), String>
    where
        S: FnMut(LayoutPair, HotkeySpec, bool) -> Result<(), String> + 'static,
        E: FnOnce() + 'static,
    {
        let mtm = MainThreadMarker::new().ok_or("the menu bar item needs the main thread")?;
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        let controller = MenuController::alloc(mtm).set_ivars(ControllerIvars {
            state: self.state,
            chosen_hotkey: Cell::new(initial.hotkey),
            recorder: RefCell::new(None),
            settings: RefCell::new(initial),
            on_save: RefCell::new(Box::new(on_save)),
            on_exit: RefCell::new(Some(Box::new(on_exit))),
            status_item: OnceCell::new(),
            permission_item: OnceCell::new(),
            window: OnceCell::new(),
        });
        let controller: Retained<MenuController> = unsafe { msg_send![super(controller), init] };
        app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
        controller.build_menu();
        app.run();
        Ok(())
    }
}
