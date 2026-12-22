//! Press-and-hold and hotkey-capture state machines, fed with raw key events.

use std::collections::HashSet;

use dictate_core::{DictateError, HotkeyEvent, KeyName, KeyTrigger, Result};

use super::keys;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    Down,
    Up,
    /// A flags-changed event carrying the raw `CGEventFlags`.
    Flags(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInput {
    pub code: u16,
    pub kind: KeyKind,
}

/// Resolves an event to `(key, is_down)`; `None` for keys we do not know about.
fn resolve(input: KeyInput, held: &HashSet<u16>) -> Option<(KeyName, bool)> {
    let name = keys::key_name(input.code)?;
    let down = match input.kind {
        KeyKind::Down => true,
        KeyKind::Up => false,
        KeyKind::Flags(flags) => keys::modifier_is_down(name, flags, held.contains(&input.code))?,
    };
    Some((name, down))
}

pub struct HotkeyState {
    required: Vec<u16>,
    held: HashSet<u16>,
    active: bool,
}

impl HotkeyState {
    pub fn new(trigger: &KeyTrigger) -> Result<Self> {
        let required = trigger
            .all_keys()
            .into_iter()
            .map(|name| {
                // Caps Lock only reports its toggle state, so a hold cannot be detected.
                if name == KeyName::CapsLock {
                    return Err(DictateError::Hotkey(
                        "CapsLock cannot be used for press-and-hold on macOS; choose another key"
                            .to_string(),
                    ));
                }
                keys::key_code(name).ok_or_else(|| {
                    DictateError::Hotkey(format!("key {name:?} is not supported on macOS"))
                })
            })
            .collect::<Result<Vec<u16>>>()?;
        Ok(Self {
            required,
            held: HashSet::new(),
            active: false,
        })
    }

    /// Feeds one event; auto-repeat is harmless because held keys form a set.
    pub fn handle(&mut self, input: KeyInput) -> Option<HotkeyEvent> {
        let (_, down) = resolve(input, &self.held)?;
        if !self.required.contains(&input.code) {
            return None;
        }
        if down {
            self.held.insert(input.code);
        } else {
            self.held.remove(&input.code);
        }
        self.transition()
    }

    /// Drops keys that are no longer physically down, for use after events were lost.
    pub fn reconcile(&mut self, is_down: impl Fn(u16) -> bool) -> Option<HotkeyEvent> {
        self.held.retain(|&code| is_down(code));
        self.transition()
    }

    fn transition(&mut self) -> Option<HotkeyEvent> {
        let now = self.required.iter().all(|code| self.held.contains(code));
        if now == self.active {
            return None;
        }
        self.active = now;
        Some(if now {
            HotkeyEvent::Pressed
        } else {
            HotkeyEvent::Released
        })
    }
}

#[derive(Default)]
pub struct CaptureState {
    held_codes: HashSet<u16>,
    held_modifiers: Vec<KeyName>,
}

impl CaptureState {
    /// Returns `Some` once capture is over: `Some(None)` if cancelled with Escape.
    pub fn handle(&mut self, input: KeyInput) -> Option<Option<KeyTrigger>> {
        let (name, down) = resolve(input, &self.held_codes)?;
        // Caps Lock cannot be used as a trigger (see `HotkeyState::new`).
        if name == KeyName::CapsLock {
            return None;
        }
        if keys::is_modifier(name) {
            if down {
                self.held_codes.insert(input.code);
                if !self.held_modifiers.contains(&name) {
                    self.held_modifiers.push(name);
                }
                return None;
            }
            // Ignore releases of modifiers that were already down when capture started.
            if !self.held_codes.remove(&input.code) {
                return None;
            }
            self.held_modifiers.retain(|&m| m != name);
            return self.held_modifiers.is_empty().then(|| {
                Some(KeyTrigger {
                    modifiers: Vec::new(),
                    key: name,
                })
            });
        }
        if !down {
            return None;
        }
        if name == KeyName::Escape && self.held_modifiers.is_empty() {
            return Some(None);
        }
        let mut modifiers = self.held_modifiers.clone();
        modifiers.sort_by_key(|&m| modifier_sort_order(m));
        Some(Some(KeyTrigger {
            modifiers,
            key: name,
        }))
    }
}

fn modifier_sort_order(name: KeyName) -> u8 {
    match name {
        KeyName::LeftCtrl | KeyName::RightCtrl => 0,
        KeyName::LeftAlt | KeyName::RightAlt => 1,
        KeyName::LeftShift | KeyName::RightShift => 2,
        KeyName::LeftSuper | KeyName::RightSuper => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT_OPTION: u16 = 0x3D;
    const LEFT_CONTROL: u16 = 0x3B;
    const KEY_D: u16 = 0x02;
    const ESCAPE: u16 = 0x35;
    const RIGHT_OPTION_DOWN: KeyKind = KeyKind::Flags(0x0008_0040);
    const LEFT_CONTROL_DOWN: KeyKind = KeyKind::Flags(0x0004_0001);
    const ALL_UP: KeyKind = KeyKind::Flags(0);

    fn input(code: u16, kind: KeyKind) -> KeyInput {
        KeyInput { code, kind }
    }

    fn state(spec: &str) -> HotkeyState {
        HotkeyState::new(&KeyTrigger::parse(spec).unwrap()).unwrap()
    }

    #[test]
    fn bare_right_modifier_press_and_release() {
        let mut s = state("RightAlt");
        assert_eq!(
            s.handle(input(RIGHT_OPTION, RIGHT_OPTION_DOWN)),
            Some(HotkeyEvent::Pressed)
        );
        assert_eq!(s.handle(input(KEY_D, KeyKind::Down)), None);
        assert_eq!(
            s.handle(input(RIGHT_OPTION, ALL_UP)),
            Some(HotkeyEvent::Released)
        );
    }

    #[test]
    fn combo_ignores_autorepeat_and_releases_on_any_key() {
        let mut s = state("Ctrl+d");
        assert_eq!(s.handle(input(LEFT_CONTROL, LEFT_CONTROL_DOWN)), None);
        assert_eq!(
            s.handle(input(KEY_D, KeyKind::Down)),
            Some(HotkeyEvent::Pressed)
        );
        assert_eq!(s.handle(input(KEY_D, KeyKind::Down)), None);
        assert_eq!(
            s.handle(input(LEFT_CONTROL, ALL_UP)),
            Some(HotkeyEvent::Released)
        );
        assert_eq!(s.handle(input(KEY_D, KeyKind::Up)), None);
    }

    #[test]
    fn reconcile_releases_a_missed_key_up() {
        let mut s = state("F9");
        assert_eq!(
            s.handle(input(0x65, KeyKind::Down)),
            Some(HotkeyEvent::Pressed)
        );
        assert_eq!(s.reconcile(|_| true), None);
        assert_eq!(s.reconcile(|_| false), Some(HotkeyEvent::Released));
    }

    #[test]
    fn rejects_caps_lock() {
        let trigger = KeyTrigger::parse("CapsLock").unwrap();
        assert!(HotkeyState::new(&trigger).is_err());
    }

    #[test]
    fn captures_bare_modifier_on_release() {
        let mut c = CaptureState::default();
        assert_eq!(c.handle(input(RIGHT_OPTION, RIGHT_OPTION_DOWN)), None);
        let got = c.handle(input(RIGHT_OPTION, ALL_UP)).unwrap().unwrap();
        assert_eq!(got, KeyTrigger::parse("RightAlt").unwrap());
    }

    #[test]
    fn captures_combo_and_escape_cancels() {
        let mut c = CaptureState::default();
        assert_eq!(c.handle(input(LEFT_CONTROL, LEFT_CONTROL_DOWN)), None);
        let got = c.handle(input(KEY_D, KeyKind::Down)).unwrap().unwrap();
        assert_eq!(got, KeyTrigger::parse("Ctrl+d").unwrap());

        let mut c = CaptureState::default();
        assert_eq!(c.handle(input(ESCAPE, KeyKind::Down)), Some(None));
    }

    #[test]
    fn capture_ignores_releases_from_before_it_started() {
        let mut c = CaptureState::default();
        assert_eq!(c.handle(input(RIGHT_OPTION, ALL_UP)), None);
    }
}
