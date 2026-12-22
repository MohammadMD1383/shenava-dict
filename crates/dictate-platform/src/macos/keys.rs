//! macOS virtual key codes (`kVK_*`, ANSI layout positions) and modifier flag bits.

use dictate_core::KeyName;

/// `kVK_Delete` (Backspace).
pub const BACKSPACE: u16 = 0x33;

// Device-independent `CGEventFlags` masks.
const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_ALTERNATE: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;

// Device-dependent (left/right) bits from `IOLLEvent.h`.
const DEVICE_LCTRL: u64 = 0x0000_0001;
const DEVICE_LSHIFT: u64 = 0x0000_0002;
const DEVICE_RSHIFT: u64 = 0x0000_0004;
const DEVICE_LCMD: u64 = 0x0000_0008;
const DEVICE_RCMD: u64 = 0x0000_0010;
const DEVICE_LALT: u64 = 0x0000_0020;
const DEVICE_RALT: u64 = 0x0000_0040;
const DEVICE_RCTRL: u64 = 0x0000_2000;

/// Every `KeyName` with its virtual key code.
///
/// PC keyboards attached to a Mac report Insert as Help, Scroll Lock as F14 and Pause as F15.
const KEY_TABLE: &[(KeyName, u16)] = &[
    (KeyName::LeftCtrl, 0x3B),
    (KeyName::RightCtrl, 0x3E),
    (KeyName::LeftShift, 0x38),
    (KeyName::RightShift, 0x3C),
    (KeyName::LeftAlt, 0x3A),
    (KeyName::RightAlt, 0x3D),
    (KeyName::LeftSuper, 0x37),
    (KeyName::RightSuper, 0x36),
    (KeyName::CapsLock, 0x39),
    (KeyName::ScrollLock, 0x6B),
    (KeyName::Pause, 0x71),
    (KeyName::Insert, 0x72),
    (KeyName::Space, 0x31),
    (KeyName::Enter, 0x24),
    (KeyName::Tab, 0x30),
    (KeyName::Escape, 0x35),
    (KeyName::F1, 0x7A),
    (KeyName::F2, 0x78),
    (KeyName::F3, 0x63),
    (KeyName::F4, 0x76),
    (KeyName::F5, 0x60),
    (KeyName::F6, 0x61),
    (KeyName::F7, 0x62),
    (KeyName::F8, 0x64),
    (KeyName::F9, 0x65),
    (KeyName::F10, 0x6D),
    (KeyName::F11, 0x67),
    (KeyName::F12, 0x6F),
    (KeyName::Letter('A'), 0x00),
    (KeyName::Letter('B'), 0x0B),
    (KeyName::Letter('C'), 0x08),
    (KeyName::Letter('D'), 0x02),
    (KeyName::Letter('E'), 0x0E),
    (KeyName::Letter('F'), 0x03),
    (KeyName::Letter('G'), 0x05),
    (KeyName::Letter('H'), 0x04),
    (KeyName::Letter('I'), 0x22),
    (KeyName::Letter('J'), 0x26),
    (KeyName::Letter('K'), 0x28),
    (KeyName::Letter('L'), 0x25),
    (KeyName::Letter('M'), 0x2E),
    (KeyName::Letter('N'), 0x2D),
    (KeyName::Letter('O'), 0x1F),
    (KeyName::Letter('P'), 0x23),
    (KeyName::Letter('Q'), 0x0C),
    (KeyName::Letter('R'), 0x0F),
    (KeyName::Letter('S'), 0x01),
    (KeyName::Letter('T'), 0x11),
    (KeyName::Letter('U'), 0x20),
    (KeyName::Letter('V'), 0x09),
    (KeyName::Letter('W'), 0x0D),
    (KeyName::Letter('X'), 0x07),
    (KeyName::Letter('Y'), 0x10),
    (KeyName::Letter('Z'), 0x06),
    (KeyName::Digit('0'), 0x1D),
    (KeyName::Digit('1'), 0x12),
    (KeyName::Digit('2'), 0x13),
    (KeyName::Digit('3'), 0x14),
    (KeyName::Digit('4'), 0x15),
    (KeyName::Digit('5'), 0x17),
    (KeyName::Digit('6'), 0x16),
    (KeyName::Digit('7'), 0x1A),
    (KeyName::Digit('8'), 0x1C),
    (KeyName::Digit('9'), 0x19),
];

pub fn key_code(name: KeyName) -> Option<u16> {
    KEY_TABLE
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, code)| code)
}

pub fn key_name(code: u16) -> Option<KeyName> {
    KEY_TABLE
        .iter()
        .find(|&&(_, c)| c == code)
        .map(|&(name, _)| name)
}

pub fn is_modifier(name: KeyName) -> bool {
    matches!(
        name,
        KeyName::LeftCtrl
            | KeyName::RightCtrl
            | KeyName::LeftShift
            | KeyName::RightShift
            | KeyName::LeftAlt
            | KeyName::RightAlt
            | KeyName::LeftSuper
            | KeyName::RightSuper
    )
}

/// Decides whether a flags-changed event for `name` is a press or a release.
///
/// Returns `None` if `name` is not a modifier. Uses the left/right device bits; events that
/// carry only the generic mask (some synthetic or remapped keyboards) toggle `was_held`.
pub fn modifier_is_down(name: KeyName, flags: u64, was_held: bool) -> Option<bool> {
    let (own, pair, generic) = match name {
        KeyName::LeftCtrl => (DEVICE_LCTRL, DEVICE_LCTRL | DEVICE_RCTRL, FLAG_CONTROL),
        KeyName::RightCtrl => (DEVICE_RCTRL, DEVICE_LCTRL | DEVICE_RCTRL, FLAG_CONTROL),
        KeyName::LeftShift => (DEVICE_LSHIFT, DEVICE_LSHIFT | DEVICE_RSHIFT, FLAG_SHIFT),
        KeyName::RightShift => (DEVICE_RSHIFT, DEVICE_LSHIFT | DEVICE_RSHIFT, FLAG_SHIFT),
        KeyName::LeftAlt => (DEVICE_LALT, DEVICE_LALT | DEVICE_RALT, FLAG_ALTERNATE),
        KeyName::RightAlt => (DEVICE_RALT, DEVICE_LALT | DEVICE_RALT, FLAG_ALTERNATE),
        KeyName::LeftSuper => (DEVICE_LCMD, DEVICE_LCMD | DEVICE_RCMD, FLAG_COMMAND),
        KeyName::RightSuper => (DEVICE_RCMD, DEVICE_LCMD | DEVICE_RCMD, FLAG_COMMAND),
        _ => return None,
    };
    Some(if flags & generic == 0 {
        false
    } else if flags & pair != 0 {
        flags & own != 0
    } else {
        !was_held
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_round_trip_and_are_unique() {
        for &(name, code) in KEY_TABLE {
            assert_eq!(key_code(name), Some(code));
            assert_eq!(key_name(code), Some(name));
        }
    }

    #[test]
    fn every_parsable_letter_and_digit_is_mapped() {
        for c in 'A'..='Z' {
            assert!(key_code(KeyName::Letter(c)).is_some(), "{c}");
        }
        for d in '0'..='9' {
            assert!(key_code(KeyName::Digit(d)).is_some(), "{d}");
        }
    }

    #[test]
    fn distinguishes_left_and_right_modifiers() {
        let right_only = FLAG_ALTERNATE | DEVICE_RALT;
        assert_eq!(
            modifier_is_down(KeyName::RightAlt, right_only, false),
            Some(true)
        );
        // Right Option released while Left Option stays down.
        let left_only = FLAG_ALTERNATE | DEVICE_LALT;
        assert_eq!(
            modifier_is_down(KeyName::RightAlt, left_only, true),
            Some(false)
        );
        assert_eq!(modifier_is_down(KeyName::RightAlt, 0, true), Some(false));
    }

    #[test]
    fn generic_only_flags_toggle() {
        assert_eq!(
            modifier_is_down(KeyName::RightSuper, FLAG_COMMAND, false),
            Some(true)
        );
        assert_eq!(
            modifier_is_down(KeyName::RightSuper, FLAG_COMMAND, true),
            Some(false)
        );
        assert_eq!(modifier_is_down(KeyName::F9, FLAG_COMMAND, false), None);
    }
}
