//! Pure mapping between macOS virtual key codes / event flags and the core's
//! AT Set 1 [`PhysicalKey`] and [`Modifiers`].

use langflip_core::hotkey::HotkeySpec;
use langflip_core::key::{Modifiers, PhysicalKey, scan};

/// Trigger used when `langflip.toml` names none: Control+Shift+L.
/// Mac keyboards have no `Pause` key, and F-keys need `fn` on most laptops.
pub const DEFAULT_HOTKEY: HotkeySpec = HotkeySpec {
    key: PhysicalKey::new(0x26, false),
    ctrl: true,
    alt: false,
    shift: true,
    meta: false,
};

const fn key(scan_code: u16) -> PhysicalKey {
    PhysicalKey::new(scan_code, false)
}

/// `(macOS virtual key code, PhysicalKey)`. Both columns are unique.
///
/// Main-block keys come before the keypad, so a reverse character lookup in table
/// order prefers the number row.
const KEYCODES: &[(u16, PhysicalKey)] = &[
    // Number row
    (0x32, key(0x29)), // Grave
    (0x12, key(0x02)),
    (0x13, key(0x03)),
    (0x14, key(0x04)),
    (0x15, key(0x05)),
    (0x17, key(0x06)),
    (0x16, key(0x07)),
    (0x1A, key(0x08)),
    (0x1C, key(0x09)),
    (0x19, key(0x0A)),
    (0x1D, key(0x0B)),
    (0x1B, key(0x0C)), // -
    (0x18, key(0x0D)), // =
    // Q row
    (0x0C, key(0x10)),
    (0x0D, key(0x11)),
    (0x0E, key(0x12)),
    (0x0F, key(0x13)),
    (0x11, key(0x14)),
    (0x10, key(0x15)),
    (0x20, key(0x16)),
    (0x22, key(0x17)),
    (0x1F, key(0x18)),
    (0x23, key(0x19)),
    (0x21, key(0x1A)), // [
    (0x1E, key(0x1B)), // ]
    // A row
    (0x00, key(0x1E)),
    (0x01, key(0x1F)),
    (0x02, key(0x20)),
    (0x03, key(0x21)),
    (0x05, key(0x22)),
    (0x04, key(0x23)),
    (0x26, key(0x24)),
    (0x28, key(0x25)),
    (0x25, key(0x26)),
    (0x29, key(0x27)), // ;
    (0x27, key(0x28)), // '
    (0x2A, key(0x2B)), // Backslash
    // Z row
    (0x0A, key(0x56)), // ISO extra key
    (0x06, key(0x2C)),
    (0x07, key(0x2D)),
    (0x08, key(0x2E)),
    (0x09, key(0x2F)),
    (0x0B, key(0x30)),
    (0x2D, key(0x31)),
    (0x2E, key(0x32)),
    (0x2B, key(0x33)), // ,
    (0x2F, key(0x34)), // .
    (0x2C, key(0x35)), // /
    (0x31, scan::SPACE),
    // Keypad
    (0x52, key(0x52)),
    (0x53, key(0x4F)),
    (0x54, key(0x50)),
    (0x55, key(0x51)),
    (0x56, key(0x4B)),
    (0x57, key(0x4C)),
    (0x58, key(0x4D)),
    (0x59, key(0x47)),
    (0x5B, key(0x48)),
    (0x5C, key(0x49)),
    (0x41, key(0x53)), // .
    (0x43, key(0x37)), // *
    (0x45, key(0x4E)), // +
    (0x4E, key(0x4A)), // -
    (0x4B, PhysicalKey::new(0x35, true)), // /
    (0x4C, scan::NUMPAD_ENTER),
    // Editing and navigation
    (0x33, scan::BACKSPACE),
    (0x24, scan::ENTER),
    (0x30, scan::TAB),
    (0x35, scan::ESCAPE),
    (0x72, scan::INSERT), // Help
    (0x75, scan::DELETE),
    (0x73, scan::HOME),
    (0x77, scan::END),
    (0x74, scan::PAGE_UP),
    (0x79, scan::PAGE_DOWN),
    (0x7E, scan::UP),
    (0x7D, scan::DOWN),
    (0x7B, scan::LEFT),
    (0x7C, scan::RIGHT),
    // Function keys
    (0x7A, key(0x3B)),
    (0x78, key(0x3C)),
    (0x63, key(0x3D)),
    (0x76, key(0x3E)),
    (0x60, key(0x3F)),
    (0x61, key(0x40)),
    (0x62, key(0x41)),
    (0x64, key(0x42)),
    (0x65, key(0x43)),
    (0x6D, key(0x44)),
    (0x67, key(0x57)),
    (0x6F, key(0x58)),
    // A PC keyboard's Scroll Lock and Pause keys arrive as F14 and F15.
    (0x6B, scan::SCROLL_LOCK),
    (0x71, scan::PAUSE),
    // Modifiers
    (0x39, scan::CAPS_LOCK),
    (0x38, scan::LEFT_SHIFT),
    (0x3C, scan::RIGHT_SHIFT),
    (0x3B, scan::LEFT_CTRL),
    (0x3E, scan::RIGHT_CTRL),
    (0x3A, scan::LEFT_ALT),
    (0x3D, scan::RIGHT_ALT),
    (0x37, scan::LEFT_META),
    (0x36, scan::RIGHT_META),
];

pub fn physical_key(keycode: u16) -> Option<PhysicalKey> {
    KEYCODES
        .iter()
        .find(|(code, _)| *code == keycode)
        .map(|(_, key)| *key)
}

pub fn keycode(key: PhysicalKey) -> Option<u16> {
    KEYCODES
        .iter()
        .find(|(_, k)| *k == key)
        .map(|(code, _)| *code)
}

/// All mapped keys in preference order for reverse character lookup.
pub fn all_keys() -> impl Iterator<Item = (u16, PhysicalKey)> {
    KEYCODES.iter().copied()
}

pub const FLAG_CAPS_LOCK: u64 = 0x0001_0000;
pub const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_OPTION: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;
pub const FLAG_FN: u64 = 0x0080_0000;

// Device-dependent left/right bits (IOLLEvent.h).
const DEV_LEFT_CONTROL: u64 = 0x0001;
pub const DEV_LEFT_SHIFT: u64 = 0x0002;
const DEV_RIGHT_SHIFT: u64 = 0x0004;
const DEV_LEFT_COMMAND: u64 = 0x0008;
const DEV_RIGHT_COMMAND: u64 = 0x0010;
const DEV_LEFT_OPTION: u64 = 0x0020;
const DEV_RIGHT_OPTION: u64 = 0x0040;
const DEV_RIGHT_CONTROL: u64 = 0x2000;

/// Decodes `CGEventFlags`. A modifier without a left/right bit counts as left.
pub fn modifiers_from_flags(flags: u64) -> Modifiers {
    let side = |general: u64, left: u64, right: u64| {
        if flags & general == 0 {
            return (false, false);
        }
        let is_right = flags & right != 0;
        (flags & left != 0 || !is_right, is_right)
    };
    let (left_shift, right_shift) = side(FLAG_SHIFT, DEV_LEFT_SHIFT, DEV_RIGHT_SHIFT);
    let (left_ctrl, right_ctrl) = side(FLAG_CONTROL, DEV_LEFT_CONTROL, DEV_RIGHT_CONTROL);
    let (left_alt, right_alt) = side(FLAG_OPTION, DEV_LEFT_OPTION, DEV_RIGHT_OPTION);
    let (left_meta, right_meta) = side(FLAG_COMMAND, DEV_LEFT_COMMAND, DEV_RIGHT_COMMAND);
    Modifiers {
        left_shift,
        right_shift,
        left_ctrl,
        right_ctrl,
        left_alt,
        right_alt,
        left_meta,
        right_meta,
        caps_lock: flags & FLAG_CAPS_LOCK != 0,
        // The Mac keypad always types digits.
        num_lock: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use langflip_core::key::{KeyKind, SUPPORTED_HOTKEY_NAMES, classify_key, parse_key_name};

    #[test]
    fn table_is_a_bijection() {
        for (i, (code, key)) in KEYCODES.iter().enumerate() {
            for (other_code, other_key) in &KEYCODES[i + 1..] {
                assert_ne!(code, other_code, "duplicate key code {code:#x}");
                assert_ne!(key, other_key, "duplicate physical key {key:?}");
            }
            assert_eq!(physical_key(*code), Some(*key));
            assert_eq!(keycode(*key), Some(*code));
        }
    }

    #[test]
    fn letters_match_apple_virtual_key_codes() {
        // kVK_ANSI_A..Z from HIToolbox/Events.h.
        let codes = [
            0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D,
            0x1F, 0x23, 0x0C, 0x0F, 0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
        ];
        for (letter, code) in ('A'..='Z').zip(codes) {
            assert_eq!(
                parse_key_name(&letter.to_string()),
                physical_key(code),
                "letter {letter}"
            );
        }
    }

    #[test]
    fn every_configurable_hotkey_exists_on_macos() {
        for name in SUPPORTED_HOTKEY_NAMES {
            let key = parse_key_name(name).unwrap();
            assert!(keycode(key).is_some(), "{name} has no macOS key code");
        }
    }

    #[test]
    fn keypad_digits_are_printable() {
        let mods = modifiers_from_flags(0);
        for code in (0x52..=0x59).chain([0x5B, 0x5C, 0x41, 0x43, 0x45, 0x4B, 0x4E]) {
            let key = physical_key(code).unwrap();
            assert_eq!(classify_key(key, mods), KeyKind::Printable, "{code:#x}");
        }
    }

    #[test]
    fn flags_decode_left_and_right_modifiers() {
        assert!(modifiers_from_flags(0).held_modifier_keys().is_empty());

        let right = modifiers_from_flags(FLAG_CONTROL | DEV_RIGHT_CONTROL);
        assert!(right.right_ctrl && !right.left_ctrl);

        let both = modifiers_from_flags(FLAG_SHIFT | DEV_LEFT_SHIFT | DEV_RIGHT_SHIFT);
        assert!(both.left_shift && both.right_shift);

        let unspecified = modifiers_from_flags(FLAG_COMMAND | FLAG_CAPS_LOCK);
        assert!(unspecified.left_meta && !unspecified.right_meta && unspecified.caps_lock);
    }
}
