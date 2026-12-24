//! Pure rules for recording a hotkey and showing it the way macOS does (`⌃⇧L`).

use langflip_core::hotkey::HotkeySpec;
use langflip_core::key::{KeyKind, Modifiers, classify_key, key_name_for, scan};

use crate::keymap;

/// Result of one key press while the hotkey field is recording.
#[derive(Debug, PartialEq, Eq)]
pub enum Recorded {
    Hotkey(HotkeySpec),
    /// Plain Escape keeps the previous hotkey.
    Cancelled,
    /// The keys cannot be a hotkey; the text says why. Recording continues.
    Rejected(&'static str),
}

pub fn record(keycode: u16, flags: u64) -> Recorded {
    let modifiers = keymap::modifiers_from_flags(flags);
    let Some(key) = keymap::physical_key(keycode) else {
        return Recorded::Rejected("Try another key");
    };
    if key == scan::ESCAPE && !modifiers.has_shortcut_modifier() && !modifiers.any_shift() {
        return Recorded::Cancelled;
    }
    // Only keys with a name can be saved in `langflip.toml`.
    if key_name_for(key).is_none() {
        return Recorded::Rejected("Try another key");
    }
    if classify_key(key, modifiers) == KeyKind::Printable {
        if flags & keymap::FLAG_FN != 0 {
            return Recorded::Rejected("fn can't be used");
        }
        if !modifiers.has_shortcut_modifier() {
            return Recorded::Rejected("Add ⌃, ⌥, or ⌘");
        }
    }
    Recorded::Hotkey(HotkeySpec {
        key,
        ctrl: modifiers.any_ctrl(),
        alt: modifiers.any_alt(),
        shift: modifiers.any_shift(),
        meta: modifiers.any_meta(),
    })
}

pub fn hotkey_label(hotkey: HotkeySpec) -> String {
    let symbols = modifier_symbols(hotkey.ctrl, hotkey.alt, hotkey.shift, hotkey.meta);
    let key = match key_name_for(hotkey.key).unwrap_or("?") {
        "Pause" => "F15",
        "ScrollLock" => "F14",
        "Grave" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "LeftBracket" => "[",
        "RightBracket" => "]",
        "Semicolon" => ";",
        "Quote" => "'",
        "Backslash" => "\\",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        name => name,
    };
    format!("{symbols}{key}")
}

/// Symbols of the modifiers held so far, shown while recording.
pub fn held_label(modifiers: Modifiers) -> String {
    modifier_symbols(
        modifiers.any_ctrl(),
        modifiers.any_alt(),
        modifiers.any_shift(),
        modifiers.any_meta(),
    )
}

/// Apple's standard order.
fn modifier_symbols(ctrl: bool, alt: bool, shift: bool, meta: bool) -> String {
    [(ctrl, '⌃'), (alt, '⌥'), (shift, '⇧'), (meta, '⌘')]
        .into_iter()
        .filter_map(|(held, symbol)| held.then_some(symbol))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::DEFAULT_HOTKEY;

    const CONTROL: u64 = 0x0004_0000;
    const COMMAND: u64 = 0x0010_0000;
    const KEY_L: u16 = 0x25;
    const KEY_1: u16 = 0x12;
    const KEY_F9: u16 = 0x65;
    const KEY_ESCAPE: u16 = 0x35;
    const KEY_LEFT: u16 = 0x7B;

    #[test]
    fn records_modifiers_and_key_together() {
        assert_eq!(
            record(KEY_L, CONTROL | keymap::FLAG_SHIFT),
            Recorded::Hotkey(DEFAULT_HOTKEY)
        );
    }

    #[test]
    fn text_keys_need_a_modifier_but_function_keys_do_not() {
        assert!(matches!(record(KEY_L, 0), Recorded::Rejected(_)));
        assert!(matches!(
            record(KEY_L, keymap::FLAG_SHIFT),
            Recorded::Rejected(_)
        ));
        assert!(matches!(
            record(KEY_L, CONTROL | keymap::FLAG_FN),
            Recorded::Rejected(_)
        ));
        // macOS sets the fn flag on every function key press.
        let Recorded::Hotkey(f9) = record(KEY_F9, keymap::FLAG_FN) else {
            panic!("F9 should be accepted");
        };
        assert_eq!(hotkey_label(f9), "F9");
    }

    #[test]
    fn escape_cancels_and_unsaveable_keys_are_rejected() {
        assert_eq!(record(KEY_ESCAPE, 0), Recorded::Cancelled);
        assert!(matches!(record(KEY_ESCAPE, COMMAND), Recorded::Rejected(_)));
        assert!(matches!(record(KEY_LEFT, COMMAND), Recorded::Rejected(_)));
    }

    #[test]
    fn labels_use_apple_symbols_in_standard_order() {
        assert_eq!(hotkey_label(DEFAULT_HOTKEY), "⌃⇧L");
        let Recorded::Hotkey(hotkey) = record(KEY_1, COMMAND | CONTROL) else {
            panic!("⌃⌘1 should be accepted");
        };
        assert_eq!(hotkey_label(hotkey), "⌃⌘1");
    }
}
