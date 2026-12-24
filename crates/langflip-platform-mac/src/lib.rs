//! Thin macOS adapter for LangFlip.
//!
//! OS calls live behind `#[cfg(target_os = "macos")]`. The pure key mapping and text
//! helpers compile everywhere, so their tests also run on Linux and Windows hosts.

pub mod keymap;
pub mod shortcut;
pub mod text;

#[cfg(target_os = "macos")]
pub mod autostart;
#[cfg(target_os = "macos")]
pub mod focus;
#[cfg(target_os = "macos")]
pub mod hook;
#[cfg(target_os = "macos")]
pub mod injector;
#[cfg(target_os = "macos")]
pub mod instance;
#[cfg(target_os = "macos")]
pub mod layout;
#[cfg(target_os = "macos")]
pub mod sources;
#[cfg(target_os = "macos")]
pub mod state;
#[cfg(target_os = "macos")]
pub mod tray;
