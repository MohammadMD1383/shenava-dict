use dictate_core::{KeyName, KeyTrigger, PasteShortcut};
use evdev::KeyCode;

pub fn key_name_to_evdev(k: KeyName) -> KeyCode {
    match k {
        KeyName::LeftCtrl => KeyCode::KEY_LEFTCTRL,
        KeyName::RightCtrl => KeyCode::KEY_RIGHTCTRL,
        KeyName::LeftShift => KeyCode::KEY_LEFTSHIFT,
        KeyName::RightShift => KeyCode::KEY_RIGHTSHIFT,
        KeyName::LeftAlt => KeyCode::KEY_LEFTALT,
        KeyName::RightAlt => KeyCode::KEY_RIGHTALT,
        KeyName::LeftSuper => KeyCode::KEY_LEFTMETA,
        KeyName::RightSuper => KeyCode::KEY_RIGHTMETA,
        KeyName::CapsLock => KeyCode::KEY_CAPSLOCK,
        KeyName::ScrollLock => KeyCode::KEY_SCROLLLOCK,
        KeyName::Pause => KeyCode::KEY_PAUSE,
        KeyName::Insert => KeyCode::KEY_INSERT,
        KeyName::Space => KeyCode::KEY_SPACE,
        KeyName::Enter => KeyCode::KEY_ENTER,
        KeyName::Tab => KeyCode::KEY_TAB,
        KeyName::Escape => KeyCode::KEY_ESC,
        KeyName::F1 => KeyCode::KEY_F1,
        KeyName::F2 => KeyCode::KEY_F2,
        KeyName::F3 => KeyCode::KEY_F3,
        KeyName::F4 => KeyCode::KEY_F4,
        KeyName::F5 => KeyCode::KEY_F5,
        KeyName::F6 => KeyCode::KEY_F6,
        KeyName::F7 => KeyCode::KEY_F7,
        KeyName::F8 => KeyCode::KEY_F8,
        KeyName::F9 => KeyCode::KEY_F9,
        KeyName::F10 => KeyCode::KEY_F10,
        KeyName::F11 => KeyCode::KEY_F11,
        KeyName::F12 => KeyCode::KEY_F12,
        KeyName::Letter(c) => match c {
            'A' => KeyCode::KEY_A,
            'B' => KeyCode::KEY_B,
            'C' => KeyCode::KEY_C,
            'D' => KeyCode::KEY_D,
            'E' => KeyCode::KEY_E,
            'F' => KeyCode::KEY_F,
            'G' => KeyCode::KEY_G,
            'H' => KeyCode::KEY_H,
            'I' => KeyCode::KEY_I,
            'J' => KeyCode::KEY_J,
            'K' => KeyCode::KEY_K,
            'L' => KeyCode::KEY_L,
            'M' => KeyCode::KEY_M,
            'N' => KeyCode::KEY_N,
            'O' => KeyCode::KEY_O,
            'P' => KeyCode::KEY_P,
            'Q' => KeyCode::KEY_Q,
            'R' => KeyCode::KEY_R,
            'S' => KeyCode::KEY_S,
            'T' => KeyCode::KEY_T,
            'U' => KeyCode::KEY_U,
            'V' => KeyCode::KEY_V,
            'W' => KeyCode::KEY_W,
            'X' => KeyCode::KEY_X,
            'Y' => KeyCode::KEY_Y,
            'Z' => KeyCode::KEY_Z,
            _ => KeyCode::KEY_UNKNOWN,
        },
        KeyName::Digit(d) => match d {
            '0' => KeyCode::KEY_0,
            '1' => KeyCode::KEY_1,
            '2' => KeyCode::KEY_2,
            '3' => KeyCode::KEY_3,
            '4' => KeyCode::KEY_4,
            '5' => KeyCode::KEY_5,
            '6' => KeyCode::KEY_6,
            '7' => KeyCode::KEY_7,
            '8' => KeyCode::KEY_8,
            '9' => KeyCode::KEY_9,
            _ => KeyCode::KEY_UNKNOWN,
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

pub fn paste_shortcut_keys(shortcut: PasteShortcut) -> (&'static [KeyCode], KeyCode) {
    match shortcut {
        PasteShortcut::ShiftInsert => (&[KeyCode::KEY_LEFTSHIFT], KeyCode::KEY_INSERT),
        PasteShortcut::CtrlV => (&[KeyCode::KEY_LEFTCTRL], KeyCode::KEY_V),
        PasteShortcut::CtrlShiftV => (
            &[KeyCode::KEY_LEFTCTRL, KeyCode::KEY_LEFTSHIFT],
            KeyCode::KEY_V,
        ),
    }
}

pub fn evdev_to_key_name(key: KeyCode) -> Option<KeyName> {
    match key {
        KeyCode::KEY_LEFTCTRL => Some(KeyName::LeftCtrl),
        KeyCode::KEY_RIGHTCTRL => Some(KeyName::RightCtrl),
        KeyCode::KEY_LEFTSHIFT => Some(KeyName::LeftShift),
        KeyCode::KEY_RIGHTSHIFT => Some(KeyName::RightShift),
        KeyCode::KEY_LEFTALT => Some(KeyName::LeftAlt),
        KeyCode::KEY_RIGHTALT => Some(KeyName::RightAlt),
        KeyCode::KEY_LEFTMETA => Some(KeyName::LeftSuper),
        KeyCode::KEY_RIGHTMETA => Some(KeyName::RightSuper),
        KeyCode::KEY_CAPSLOCK => Some(KeyName::CapsLock),
        KeyCode::KEY_SCROLLLOCK => Some(KeyName::ScrollLock),
        KeyCode::KEY_PAUSE => Some(KeyName::Pause),
        KeyCode::KEY_INSERT => Some(KeyName::Insert),
        KeyCode::KEY_SPACE => Some(KeyName::Space),
        KeyCode::KEY_ENTER => Some(KeyName::Enter),
        KeyCode::KEY_TAB => Some(KeyName::Tab),
        KeyCode::KEY_ESC => Some(KeyName::Escape),
        KeyCode::KEY_F1 => Some(KeyName::F1),
        KeyCode::KEY_F2 => Some(KeyName::F2),
        KeyCode::KEY_F3 => Some(KeyName::F3),
        KeyCode::KEY_F4 => Some(KeyName::F4),
        KeyCode::KEY_F5 => Some(KeyName::F5),
        KeyCode::KEY_F6 => Some(KeyName::F6),
        KeyCode::KEY_F7 => Some(KeyName::F7),
        KeyCode::KEY_F8 => Some(KeyName::F8),
        KeyCode::KEY_F9 => Some(KeyName::F9),
        KeyCode::KEY_F10 => Some(KeyName::F10),
        KeyCode::KEY_F11 => Some(KeyName::F11),
        KeyCode::KEY_F12 => Some(KeyName::F12),
        KeyCode::KEY_A => Some(KeyName::Letter('A')),
        KeyCode::KEY_B => Some(KeyName::Letter('B')),
        KeyCode::KEY_C => Some(KeyName::Letter('C')),
        KeyCode::KEY_D => Some(KeyName::Letter('D')),
        KeyCode::KEY_E => Some(KeyName::Letter('E')),
        KeyCode::KEY_F => Some(KeyName::Letter('F')),
        KeyCode::KEY_G => Some(KeyName::Letter('G')),
        KeyCode::KEY_H => Some(KeyName::Letter('H')),
        KeyCode::KEY_I => Some(KeyName::Letter('I')),
        KeyCode::KEY_J => Some(KeyName::Letter('J')),
        KeyCode::KEY_K => Some(KeyName::Letter('K')),
        KeyCode::KEY_L => Some(KeyName::Letter('L')),
        KeyCode::KEY_M => Some(KeyName::Letter('M')),
        KeyCode::KEY_N => Some(KeyName::Letter('N')),
        KeyCode::KEY_O => Some(KeyName::Letter('O')),
        KeyCode::KEY_P => Some(KeyName::Letter('P')),
        KeyCode::KEY_Q => Some(KeyName::Letter('Q')),
        KeyCode::KEY_R => Some(KeyName::Letter('R')),
        KeyCode::KEY_S => Some(KeyName::Letter('S')),
        KeyCode::KEY_T => Some(KeyName::Letter('T')),
        KeyCode::KEY_U => Some(KeyName::Letter('U')),
        KeyCode::KEY_V => Some(KeyName::Letter('V')),
        KeyCode::KEY_W => Some(KeyName::Letter('W')),
        KeyCode::KEY_X => Some(KeyName::Letter('X')),
        KeyCode::KEY_Y => Some(KeyName::Letter('Y')),
        KeyCode::KEY_Z => Some(KeyName::Letter('Z')),
        KeyCode::KEY_0 => Some(KeyName::Digit('0')),
        KeyCode::KEY_1 => Some(KeyName::Digit('1')),
        KeyCode::KEY_2 => Some(KeyName::Digit('2')),
        KeyCode::KEY_3 => Some(KeyName::Digit('3')),
        KeyCode::KEY_4 => Some(KeyName::Digit('4')),
        KeyCode::KEY_5 => Some(KeyName::Digit('5')),
        KeyCode::KEY_6 => Some(KeyName::Digit('6')),
        KeyCode::KEY_7 => Some(KeyName::Digit('7')),
        KeyCode::KEY_8 => Some(KeyName::Digit('8')),
        KeyCode::KEY_9 => Some(KeyName::Digit('9')),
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

#[cfg(test)]
mod mapping_tests {
    use super::*;

    fn portal(spec: &str) -> String {
        trigger_to_portal_string(&KeyTrigger::parse(spec).unwrap())
    }

    #[test]
    fn portal_strings_use_portal_key_tokens() {
        assert_eq!(portal("Ctrl+Alt+D"), "CTRL+ALT+d");
        assert_eq!(portal("RightCtrl+RightShift+7"), "CTRL+SHIFT+7");
        assert_eq!(portal("Super+Space"), "LOGO+space");
        assert_eq!(portal("RightAlt"), "ALT_R");
        assert_eq!(portal("Ctrl+Enter"), "CTRL+Return");
        assert_eq!(portal("CapsLock"), "Caps_Lock");
        assert_eq!(portal("F12"), "F12");
    }

    #[test]
    fn paste_shortcuts_map_to_modifiers_and_key() {
        let cases: [(PasteShortcut, &[KeyCode], KeyCode); 3] = [
            (
                PasteShortcut::ShiftInsert,
                &[KeyCode::KEY_LEFTSHIFT],
                KeyCode::KEY_INSERT,
            ),
            (
                PasteShortcut::CtrlV,
                &[KeyCode::KEY_LEFTCTRL],
                KeyCode::KEY_V,
            ),
            (
                PasteShortcut::CtrlShiftV,
                &[KeyCode::KEY_LEFTCTRL, KeyCode::KEY_LEFTSHIFT],
                KeyCode::KEY_V,
            ),
        ];
        for (shortcut, modifiers, key) in cases {
            assert_eq!(paste_shortcut_keys(shortcut), (modifiers, key));
        }
    }

    #[test]
    fn unmapped_keys_are_reported_as_unknown() {
        assert_eq!(
            key_name_to_evdev(KeyName::Letter('é')),
            KeyCode::KEY_UNKNOWN
        );
        assert_eq!(key_name_to_evdev(KeyName::Digit('x')), KeyCode::KEY_UNKNOWN);
        assert_eq!(evdev_to_key_name(KeyCode::KEY_F13), None);
        assert_eq!(evdev_to_key_name(KeyCode::KEY_UNKNOWN), None);
    }
}
