use dictate_core::{KeyName, KeyTrigger, PasteShortcut};
use evdev::Key;

pub fn key_name_to_evdev(k: KeyName) -> Key {
    match k {
        KeyName::LeftCtrl => Key::KEY_LEFTCTRL,
        KeyName::RightCtrl => Key::KEY_RIGHTCTRL,
        KeyName::LeftShift => Key::KEY_LEFTSHIFT,
        KeyName::RightShift => Key::KEY_RIGHTSHIFT,
        KeyName::LeftAlt => Key::KEY_LEFTALT,
        KeyName::RightAlt => Key::KEY_RIGHTALT,
        KeyName::LeftSuper => Key::KEY_LEFTMETA,
        KeyName::RightSuper => Key::KEY_RIGHTMETA,
        KeyName::CapsLock => Key::KEY_CAPSLOCK,
        KeyName::ScrollLock => Key::KEY_SCROLLLOCK,
        KeyName::Pause => Key::KEY_PAUSE,
        KeyName::Insert => Key::KEY_INSERT,
        KeyName::Space => Key::KEY_SPACE,
        KeyName::Enter => Key::KEY_ENTER,
        KeyName::Tab => Key::KEY_TAB,
        KeyName::Escape => Key::KEY_ESC,
        KeyName::F1 => Key::KEY_F1,
        KeyName::F2 => Key::KEY_F2,
        KeyName::F3 => Key::KEY_F3,
        KeyName::F4 => Key::KEY_F4,
        KeyName::F5 => Key::KEY_F5,
        KeyName::F6 => Key::KEY_F6,
        KeyName::F7 => Key::KEY_F7,
        KeyName::F8 => Key::KEY_F8,
        KeyName::F9 => Key::KEY_F9,
        KeyName::F10 => Key::KEY_F10,
        KeyName::F11 => Key::KEY_F11,
        KeyName::F12 => Key::KEY_F12,
        KeyName::Letter(c) => match c {
            'A' => Key::KEY_A,
            'B' => Key::KEY_B,
            'C' => Key::KEY_C,
            'D' => Key::KEY_D,
            'E' => Key::KEY_E,
            'F' => Key::KEY_F,
            'G' => Key::KEY_G,
            'H' => Key::KEY_H,
            'I' => Key::KEY_I,
            'J' => Key::KEY_J,
            'K' => Key::KEY_K,
            'L' => Key::KEY_L,
            'M' => Key::KEY_M,
            'N' => Key::KEY_N,
            'O' => Key::KEY_O,
            'P' => Key::KEY_P,
            'Q' => Key::KEY_Q,
            'R' => Key::KEY_R,
            'S' => Key::KEY_S,
            'T' => Key::KEY_T,
            'U' => Key::KEY_U,
            'V' => Key::KEY_V,
            'W' => Key::KEY_W,
            'X' => Key::KEY_X,
            'Y' => Key::KEY_Y,
            'Z' => Key::KEY_Z,
            _ => Key::KEY_UNKNOWN,
        },
        KeyName::Digit(d) => match d {
            '0' => Key::KEY_0,
            '1' => Key::KEY_1,
            '2' => Key::KEY_2,
            '3' => Key::KEY_3,
            '4' => Key::KEY_4,
            '5' => Key::KEY_5,
            '6' => Key::KEY_6,
            '7' => Key::KEY_7,
            '8' => Key::KEY_8,
            '9' => Key::KEY_9,
            _ => Key::KEY_UNKNOWN,
        },
    }
}

pub fn trigger_to_portal_string(trigger: &KeyTrigger) -> String {
    let mut parts: Vec<String> = trigger
        .modifiers
        .iter()
        .map(|m| portal_key_token(*m))
        .collect();
    parts.push(portal_key_token(trigger.key));
    parts.join("+")
}

fn portal_key_token(k: KeyName) -> String {
    match k {
        KeyName::LeftCtrl | KeyName::RightCtrl => "CTRL".to_string(),
        KeyName::LeftShift | KeyName::RightShift => "SHIFT".to_string(),
        KeyName::LeftAlt => "ALT".to_string(),
        KeyName::RightAlt => "ALT_R".to_string(),
        KeyName::LeftSuper | KeyName::RightSuper => "LOGO".to_string(),
        KeyName::CapsLock => "Caps_Lock".to_string(),
        KeyName::ScrollLock => "Scroll_Lock".to_string(),
        KeyName::Pause => "Pause".to_string(),
        KeyName::Insert => "Insert".to_string(),
        KeyName::Space => "space".to_string(),
        KeyName::Enter => "Return".to_string(),
        KeyName::Tab => "Tab".to_string(),
        KeyName::Escape => "Escape".to_string(),
        KeyName::F1 => "F1".to_string(),
        KeyName::F2 => "F2".to_string(),
        KeyName::F3 => "F3".to_string(),
        KeyName::F4 => "F4".to_string(),
        KeyName::F5 => "F5".to_string(),
        KeyName::F6 => "F6".to_string(),
        KeyName::F7 => "F7".to_string(),
        KeyName::F8 => "F8".to_string(),
        KeyName::F9 => "F9".to_string(),
        KeyName::F10 => "F10".to_string(),
        KeyName::F11 => "F11".to_string(),
        KeyName::F12 => "F12".to_string(),
        KeyName::Letter(c) => c.to_ascii_lowercase().to_string(),
        KeyName::Digit(d) => d.to_string(),
    }
}

pub fn paste_shortcut_keys(shortcut: PasteShortcut) -> (&'static [Key], Key) {
    match shortcut {
        PasteShortcut::ShiftInsert => (&[Key::KEY_LEFTSHIFT], Key::KEY_INSERT),
        PasteShortcut::CtrlV => (&[Key::KEY_LEFTCTRL], Key::KEY_V),
        PasteShortcut::CtrlShiftV => (&[Key::KEY_LEFTCTRL, Key::KEY_LEFTSHIFT], Key::KEY_V),
    }
}
