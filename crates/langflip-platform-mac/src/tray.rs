//! Menu bar item and Settings window (AppKit).

use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use langflip_core::hotkey::HotkeySpec;
use langflip_core::key::{SUPPORTED_HOTKEY_NAMES, key_name_for, parse_key_name};
use langflip_core::layout::{LayoutId, LayoutPair};
use langflip_core::ports::{SettingsSnapshot, TrayHost};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSBackingStoreType, NSButton,
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuDelegate, NSMenuItem,
    NSPopUpButton, NSStatusBar, NSStatusItem, NSTextField, NSVariableStatusItemLength, NSView,
    NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string};

use crate::state::SharedState;

const ACCESSIBILITY_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";

type SaveHandler = Box<dyn FnMut(LayoutPair, HotkeySpec, bool) -> Result<(), String>>;
type ExitHandler = Box<dyn FnOnce()>;

struct SettingsWindow {
    window: Retained<NSWindow>,
    primary: Retained<NSPopUpButton>,
    secondary: Retained<NSPopUpButton>,
    key: Retained<NSPopUpButton>,
    ctrl: Retained<NSButton>,
    alt: Retained<NSButton>,
    shift: Retained<NSButton>,
    meta: Retained<NSButton>,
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

        #[unsafe(method(saveSettings:))]
        fn save_settings(&self, _sender: Option<&NSObject>) {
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
        const HEIGHT: f64 = 262.0;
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

        let popup = |label: &str, y: f64| {
            let text = NSTextField::labelWithString(&NSString::from_str(label), mtm);
            text.setFrame(rect(LABEL_X, y + 4.0, LABEL_WIDTH, 18.0));
            content.addSubview(&text);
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
        let push_button = |label: &str, action: Sel, key: &str, x: f64, width: f64| {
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
            button.setFrame(rect(x, 14.0, width, 32.0));
            content.addSubview(&button);
        };

        let primary = popup("Language 1", 216.0);
        let secondary = popup("Language 2", 182.0);
        let key = popup("Hotkey", 138.0);
        let ctrl = checkbox("Control", FIELD_X, 112.0, 120.0);
        let alt = checkbox("Option", FIELD_X + 124.0, 112.0, 120.0);
        let shift = checkbox("Shift", FIELD_X, 88.0, 120.0);
        let meta = checkbox("Command", FIELD_X + 124.0, 88.0, 120.0);
        let auto_start = checkbox("Start at login", FIELD_X, 56.0, FIELD_WIDTH);
        push_button("Cancel", sel!(cancelSettings:), "\u{1b}", WIDTH - 204.0, 90.0);
        push_button("Quit LangFlip", sel!(quit:), "", 14.0, 120.0);
        push_button("Save", sel!(saveSettings:), "\r", WIDTH - 108.0, 90.0);

        let settings = self.ivars().settings.borrow();
        for popup in [&primary, &secondary] {
            for layout in &settings.installed_layouts {
                popup.addItemWithTitle(&NSString::from_str(&layout.display_name));
            }
        }
        for name in SUPPORTED_HOTKEY_NAMES {
            let title = match *name {
                "Pause" => "F15 (Pause)",
                "ScrollLock" => "F14 (Scroll Lock)",
                other => other,
            };
            key.addItemWithTitle(&NSString::from_str(title));
        }

        window.setContentView(Some(&content));
        SettingsWindow {
            window,
            primary,
            secondary,
            key,
            ctrl,
            alt,
            shift,
            meta,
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
        let key_index = key_name_for(settings.hotkey.key)
            .and_then(|name| SUPPORTED_HOTKEY_NAMES.iter().position(|n| *n == name));
        window
            .key
            .selectItemAtIndex(key_index.map_or(-1, |i| i as isize));
        set_checked(&window.ctrl, settings.hotkey.ctrl);
        set_checked(&window.alt, settings.hotkey.alt);
        set_checked(&window.shift, settings.hotkey.shift);
        set_checked(&window.meta, settings.hotkey.meta);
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

        let name = usize::try_from(window.key.indexOfSelectedItem())
            .ok()
            .and_then(|i| SUPPORTED_HOTKEY_NAMES.get(i))
            .ok_or("Choose a hotkey.")?;
        let hotkey = HotkeySpec {
            key: parse_key_name(name).ok_or("Choose a hotkey.")?,
            ctrl: is_checked(&window.ctrl),
            alt: is_checked(&window.alt),
            shift: is_checked(&window.shift),
            meta: is_checked(&window.meta),
        };
        let types_text = name.len() == 1 || *name == "Space";
        if types_text && !(hotkey.ctrl || hotkey.alt || hotkey.meta) {
            return Err(format!(
                "Add Control, Option, or Command to {name}, or you could no longer type it."
            ));
        }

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
