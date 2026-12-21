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

pub fn evdev_to_key_name(key: Key) -> Option<KeyName> {
    match key {
        Key::KEY_LEFTCTRL => Some(KeyName::LeftCtrl),
        Key::KEY_RIGHTCTRL => Some(KeyName::RightCtrl),
        Key::KEY_LEFTSHIFT => Some(KeyName::LeftShift),
        Key::KEY_RIGHTSHIFT => Some(KeyName::RightShift),
        Key::KEY_LEFTALT => Some(KeyName::LeftAlt),
        Key::KEY_RIGHTALT => Some(KeyName::RightAlt),
        Key::KEY_LEFTMETA => Some(KeyName::LeftSuper),
        Key::KEY_RIGHTMETA => Some(KeyName::RightSuper),
        Key::KEY_CAPSLOCK => Some(KeyName::CapsLock),
        Key::KEY_SCROLLLOCK => Some(KeyName::ScrollLock),
        Key::KEY_PAUSE => Some(KeyName::Pause),
        Key::KEY_INSERT => Some(KeyName::Insert),
        Key::KEY_SPACE => Some(KeyName::Space),
        Key::KEY_ENTER => Some(KeyName::Enter),
        Key::KEY_TAB => Some(KeyName::Tab),
        Key::KEY_ESC => Some(KeyName::Escape),
        Key::KEY_F1 => Some(KeyName::F1),
        Key::KEY_F2 => Some(KeyName::F2),
        Key::KEY_F3 => Some(KeyName::F3),
        Key::KEY_F4 => Some(KeyName::F4),
        Key::KEY_F5 => Some(KeyName::F5),
        Key::KEY_F6 => Some(KeyName::F6),
        Key::KEY_F7 => Some(KeyName::F7),
        Key::KEY_F8 => Some(KeyName::F8),
        Key::KEY_F9 => Some(KeyName::F9),
        Key::KEY_F10 => Some(KeyName::F10),
        Key::KEY_F11 => Some(KeyName::F11),
        Key::KEY_F12 => Some(KeyName::F12),
        Key::KEY_A => Some(KeyName::Letter('A')),
        Key::KEY_B => Some(KeyName::Letter('B')),
        Key::KEY_C => Some(KeyName::Letter('C')),
        Key::KEY_D => Some(KeyName::Letter('D')),
        Key::KEY_E => Some(KeyName::Letter('E')),
        Key::KEY_F => Some(KeyName::Letter('F')),
        Key::KEY_G => Some(KeyName::Letter('G')),
        Key::KEY_H => Some(KeyName::Letter('H')),
        Key::KEY_I => Some(KeyName::Letter('I')),
        Key::KEY_J => Some(KeyName::Letter('J')),
        Key::KEY_K => Some(KeyName::Letter('K')),
        Key::KEY_L => Some(KeyName::Letter('L')),
        Key::KEY_M => Some(KeyName::Letter('M')),
        Key::KEY_N => Some(KeyName::Letter('N')),
        Key::KEY_O => Some(KeyName::Letter('O')),
        Key::KEY_P => Some(KeyName::Letter('P')),
        Key::KEY_Q => Some(KeyName::Letter('Q')),
        Key::KEY_R => Some(KeyName::Letter('R')),
        Key::KEY_S => Some(KeyName::Letter('S')),
        Key::KEY_T => Some(KeyName::Letter('T')),
        Key::KEY_U => Some(KeyName::Letter('U')),
        Key::KEY_V => Some(KeyName::Letter('V')),
        Key::KEY_W => Some(KeyName::Letter('W')),
        Key::KEY_X => Some(KeyName::Letter('X')),
        Key::KEY_Y => Some(KeyName::Letter('Y')),
        Key::KEY_Z => Some(KeyName::Letter('Z')),
        Key::KEY_0 => Some(KeyName::Digit('0')),
        Key::KEY_1 => Some(KeyName::Digit('1')),
        Key::KEY_2 => Some(KeyName::Digit('2')),
        Key::KEY_3 => Some(KeyName::Digit('3')),
        Key::KEY_4 => Some(KeyName::Digit('4')),
        Key::KEY_5 => Some(KeyName::Digit('5')),
        Key::KEY_6 => Some(KeyName::Digit('6')),
        Key::KEY_7 => Some(KeyName::Digit('7')),
        Key::KEY_8 => Some(KeyName::Digit('8')),
        Key::KEY_9 => Some(KeyName::Digit('9')),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evdev_key_name_round_trip() {
        let mut all = vec![
            KeyName::LeftCtrl,
            KeyName::RightCtrl,
            KeyName::LeftShift,
            KeyName::RightShift,
            KeyName::LeftAlt,
            KeyName::RightAlt,
            KeyName::LeftSuper,
            KeyName::RightSuper,
            KeyName::CapsLock,
            KeyName::ScrollLock,
            KeyName::Pause,
            KeyName::Insert,
            KeyName::Space,
            KeyName::Enter,
            KeyName::Tab,
            KeyName::Escape,
            KeyName::F1,
            KeyName::F2,
            KeyName::F3,
            KeyName::F4,
            KeyName::F5,
            KeyName::F6,
            KeyName::F7,
            KeyName::F8,
            KeyName::F9,
            KeyName::F10,
            KeyName::F11,
            KeyName::F12,
        ];
        for c in 'A'..='Z' {
            all.push(KeyName::Letter(c));
        }
        for d in '0'..='9' {
            all.push(KeyName::Digit(d));
        }
        for k in all {
            let ev = key_name_to_evdev(k);
            assert_eq!(evdev_to_key_name(ev), Some(k));
        }
    }
}
