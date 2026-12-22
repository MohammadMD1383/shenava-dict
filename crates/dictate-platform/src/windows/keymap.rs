//! Mapping between Windows virtual-key codes and [`KeyName`].

use dictate_core::KeyName;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_CANCEL, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_F1, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7,
    VK_F8, VK_F9, VK_F10, VK_F11, VK_F12, VK_INSERT, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MENU, VK_PAUSE, VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SHIFT,
    VK_SPACE, VK_TAB,
};

/// Scan code of the fake Left Ctrl that AltGr layouts emit just before Right Alt.
const ALTGR_FAKE_CTRL_SCAN: u32 = 0x21D;
const RIGHT_SHIFT_SCAN: u32 = 0x36;

/// Translates the fields of a `KBDLLHOOKSTRUCT` into a [`KeyName`].
/// Returns `None` for unsupported keys and for the synthetic AltGr Ctrl.
pub fn key_from_event(vk: u32, scan: u32, extended: bool) -> Option<KeyName> {
    let vk = u16::try_from(vk).ok()?;
    Some(match vk {
        VK_LCONTROL if scan == ALTGR_FAKE_CTRL_SCAN => return None,
        VK_LCONTROL => KeyName::LeftCtrl,
        VK_RCONTROL => KeyName::RightCtrl,
        VK_CONTROL if scan == ALTGR_FAKE_CTRL_SCAN => return None,
        VK_CONTROL if extended => KeyName::RightCtrl,
        VK_CONTROL => KeyName::LeftCtrl,
        VK_LSHIFT => KeyName::LeftShift,
        VK_RSHIFT => KeyName::RightShift,
        VK_SHIFT if scan == RIGHT_SHIFT_SCAN => KeyName::RightShift,
        VK_SHIFT => KeyName::LeftShift,
        VK_LMENU => KeyName::LeftAlt,
        VK_RMENU => KeyName::RightAlt,
        VK_MENU if extended => KeyName::RightAlt,
        VK_MENU => KeyName::LeftAlt,
        VK_LWIN => KeyName::LeftSuper,
        VK_RWIN => KeyName::RightSuper,
        VK_CAPITAL => KeyName::CapsLock,
        VK_SCROLL => KeyName::ScrollLock,
        VK_PAUSE => KeyName::Pause,
        // With Ctrl held, both Pause and ScrollLock report VK_CANCEL.
        VK_CANCEL if extended => KeyName::Pause,
        VK_CANCEL => KeyName::ScrollLock,
        // The non-extended variants are numpad keys with NumLock off / main Enter.
        VK_INSERT if extended => KeyName::Insert,
        VK_RETURN if !extended => KeyName::Enter,
        VK_SPACE => KeyName::Space,
        VK_TAB => KeyName::Tab,
        VK_ESCAPE => KeyName::Escape,
        VK_F1 => KeyName::F1,
        VK_F2 => KeyName::F2,
        VK_F3 => KeyName::F3,
        VK_F4 => KeyName::F4,
        VK_F5 => KeyName::F5,
        VK_F6 => KeyName::F6,
        VK_F7 => KeyName::F7,
        VK_F8 => KeyName::F8,
        VK_F9 => KeyName::F9,
        VK_F10 => KeyName::F10,
        VK_F11 => KeyName::F11,
        VK_F12 => KeyName::F12,
        0x41..=0x5A => KeyName::Letter(char::from(vk as u8)),
        0x30..=0x39 => KeyName::Digit(char::from(vk as u8)),
        _ => return None,
    })
}

/// The virtual-key code used to query the live state of `key`.
pub fn virtual_key(key: KeyName) -> u16 {
    match key {
        KeyName::LeftCtrl => VK_LCONTROL,
        KeyName::RightCtrl => VK_RCONTROL,
        KeyName::LeftShift => VK_LSHIFT,
        KeyName::RightShift => VK_RSHIFT,
        KeyName::LeftAlt => VK_LMENU,
        KeyName::RightAlt => VK_RMENU,
        KeyName::LeftSuper => VK_LWIN,
        KeyName::RightSuper => VK_RWIN,
        KeyName::CapsLock => VK_CAPITAL,
        KeyName::ScrollLock => VK_SCROLL,
        KeyName::Pause => VK_PAUSE,
        KeyName::Insert => VK_INSERT,
        KeyName::Space => VK_SPACE,
        KeyName::Enter => VK_RETURN,
        KeyName::Tab => VK_TAB,
        KeyName::Escape => VK_ESCAPE,
        KeyName::F1 => VK_F1,
        KeyName::F2 => VK_F2,
        KeyName::F3 => VK_F3,
        KeyName::F4 => VK_F4,
        KeyName::F5 => VK_F5,
        KeyName::F6 => VK_F6,
        KeyName::F7 => VK_F7,
        KeyName::F8 => VK_F8,
        KeyName::F9 => VK_F9,
        KeyName::F10 => VK_F10,
        KeyName::F11 => VK_F11,
        KeyName::F12 => VK_F12,
        KeyName::Letter(c) => c.to_ascii_uppercase() as u16,
        KeyName::Digit(d) => d as u16,
    }
}

pub fn is_modifier(key: KeyName) -> bool {
    modifier_bit(key) != 0
}

/// A distinct bit for each modifier key, `0` for every other key.
pub fn modifier_bit(key: KeyName) -> u32 {
    match key {
        KeyName::LeftCtrl => 1 << 0,
        KeyName::RightCtrl => 1 << 1,
        KeyName::LeftShift => 1 << 2,
        KeyName::RightShift => 1 << 3,
        KeyName::LeftAlt => 1 << 4,
        KeyName::RightAlt => 1 << 5,
        KeyName::LeftSuper => 1 << 6,
        KeyName::RightSuper => 1 << 7,
        _ => 0,
    }
}

/// Modifiers whose lone release activates a menu bar or the Start menu.
pub fn opens_menu_on_release(key: KeyName) -> bool {
    matches!(
        key,
        KeyName::LeftAlt | KeyName::RightAlt | KeyName::LeftSuper | KeyName::RightSuper
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_name_round_trips() {
        let mut keys = [
            "Ctrl",
            "RightCtrl",
            "Shift",
            "RightShift",
            "Alt",
            "RightAlt",
            "Super",
            "RightSuper",
            "CapsLock",
            "ScrollLock",
            "Pause",
            "Insert",
            "Space",
            "Enter",
            "Tab",
            "Escape",
            "F1",
            "F2",
            "F3",
            "F4",
            "F5",
            "F6",
            "F7",
            "F8",
            "F9",
            "F10",
            "F11",
            "F12",
        ]
        .map(|s| KeyName::parse(s).unwrap())
        .to_vec();
        keys.extend(('A'..='Z').map(KeyName::Letter));
        keys.extend(('0'..='9').map(KeyName::Digit));

        for key in keys {
            let extended = key == KeyName::Insert;
            let vk = u32::from(virtual_key(key));
            assert_eq!(key_from_event(vk, 0, extended), Some(key), "{key:?}");
        }
    }

    #[test]
    fn ignores_altgr_fake_ctrl_and_numpad_aliases() {
        assert_eq!(key_from_event(VK_LCONTROL.into(), 0x21D, false), None);
        assert_eq!(
            key_from_event(VK_RMENU.into(), 0x38, true),
            Some(KeyName::RightAlt)
        );
        assert_eq!(key_from_event(VK_INSERT.into(), 0x52, false), None);
        assert_eq!(key_from_event(VK_RETURN.into(), 0x1C, true), None);
    }

    #[test]
    fn resolves_generic_modifier_codes() {
        assert_eq!(
            key_from_event(VK_CONTROL.into(), 0x1D, true),
            Some(KeyName::RightCtrl)
        );
        assert_eq!(
            key_from_event(VK_SHIFT.into(), 0x36, false),
            Some(KeyName::RightShift)
        );
        assert_eq!(
            key_from_event(VK_MENU.into(), 0x38, false),
            Some(KeyName::LeftAlt)
        );
    }
}
