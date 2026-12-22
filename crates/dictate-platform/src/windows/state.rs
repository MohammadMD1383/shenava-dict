//! Platform-independent press-and-hold and hotkey-capture state machines.

use std::collections::HashSet;

use dictate_core::{HotkeyEvent, KeyName, KeyTrigger};

use super::keymap::{is_modifier, opens_menu_on_release};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub event: Option<HotkeyEvent>,
    /// Whether the key event must be hidden from other applications.
    pub swallow: bool,
}

/// Whether the trigger's final key is hidden from applications while used as a hotkey.
///
/// Modifiers (RightAlt is AltGr on many layouts) are never swallowed. Keys that
/// type text are swallowed only as part of a combo; dedicated keys always are.
fn swallows_key(trigger: &KeyTrigger) -> bool {
    if is_modifier(trigger.key) {
        return false;
    }
    !trigger.modifiers.is_empty()
        || !matches!(
            trigger.key,
            KeyName::Space
                | KeyName::Enter
                | KeyName::Tab
                | KeyName::Escape
                | KeyName::Letter(_)
                | KeyName::Digit(_)
        )
}

pub struct HotkeyState {
    trigger: KeyTrigger,
    held: HashSet<KeyName>,
    active: bool,
    swallowing: bool,
    /// Keys reported up by the OS on the previous [`Self::tick`].
    missing: HashSet<KeyName>,
}

impl HotkeyState {
    pub fn new(trigger: KeyTrigger) -> Self {
        Self {
            trigger,
            held: HashSet::new(),
            active: false,
            swallowing: false,
            missing: HashSet::new(),
        }
    }

    /// Whether activating the trigger requires masking a later Alt/Win release.
    pub fn needs_menu_mask(&self) -> bool {
        opens_menu_on_release(self.trigger.key)
            || self
                .trigger
                .modifiers
                .iter()
                .copied()
                .any(opens_menu_on_release)
    }

    /// Handles a physical key event. `is_down` reports the OS view of a key and
    /// is used to forget keys whose release the hook never saw (lock screen, UAC).
    pub fn on_key(
        &mut self,
        key: KeyName,
        down: bool,
        is_down: impl Fn(KeyName) -> bool,
    ) -> Outcome {
        let is_trigger = key == self.trigger.key;
        if !is_trigger && !self.trigger.modifiers.contains(&key) {
            return Outcome {
                event: None,
                swallow: false,
            };
        }

        let stale: Vec<KeyName> = self
            .held
            .iter()
            .copied()
            .filter(|&k| k != key && !self.is_hidden(k) && !is_down(k))
            .collect();
        for k in stale {
            self.held.remove(&k);
        }

        let mut swallow = false;
        if down {
            let first_press = self.held.insert(key);
            if is_trigger {
                if first_press {
                    self.swallowing = swallows_key(&self.trigger)
                        && self.trigger.modifiers.iter().all(|m| self.held.contains(m));
                }
                swallow = self.swallowing;
            }
        } else {
            self.held.remove(&key);
            if is_trigger {
                swallow = self.swallowing;
                self.swallowing = false;
            }
        }

        Outcome {
            event: self.transition(),
            swallow,
        }
    }

    /// Periodic reconciliation with the OS key state. A key must be reported up
    /// twice in a row because the OS state lags slightly behind the hook.
    pub fn tick(&mut self, is_down: impl Fn(KeyName) -> bool) -> Option<HotkeyEvent> {
        let up: HashSet<KeyName> = self
            .held
            .iter()
            .copied()
            .filter(|&k| !self.is_hidden(k) && !is_down(k))
            .collect();
        for k in up.intersection(&self.missing) {
            self.held.remove(k);
        }
        self.missing = up;
        self.transition()
    }

    /// Swallowed keys never reach the OS key state, so it cannot be consulted.
    fn is_hidden(&self, key: KeyName) -> bool {
        self.swallowing && key == self.trigger.key
    }

    fn transition(&mut self) -> Option<HotkeyEvent> {
        let now_active = self.held.contains(&self.trigger.key)
            && self.trigger.modifiers.iter().all(|m| self.held.contains(m));
        if now_active == self.active {
            return None;
        }
        self.active = now_active;
        Some(if now_active {
            HotkeyEvent::Pressed
        } else {
            HotkeyEvent::Released
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capture {
    Pending,
    Cancelled,
    Captured(KeyTrigger),
}

pub struct CaptureState {
    /// Keys already down when capture started; ignored until released.
    preheld: HashSet<KeyName>,
    modifiers: HashSet<KeyName>,
}

impl CaptureState {
    pub fn new(preheld: HashSet<KeyName>) -> Self {
        Self {
            preheld,
            modifiers: HashSet::new(),
        }
    }

    pub fn on_key(&mut self, key: KeyName, down: bool) -> Capture {
        if self.preheld.contains(&key) {
            if !down {
                self.preheld.remove(&key);
            }
            return Capture::Pending;
        }
        if down {
            if key == KeyName::Escape && self.modifiers.is_empty() {
                return Capture::Cancelled;
            }
            if is_modifier(key) {
                self.modifiers.insert(key);
                return Capture::Pending;
            }
            let mut modifiers: Vec<KeyName> = self.modifiers.iter().copied().collect();
            modifiers.sort_by_key(|m| modifier_sort_order(*m));
            return Capture::Captured(KeyTrigger { modifiers, key });
        }
        if self.modifiers.remove(&key) && self.modifiers.is_empty() {
            return Capture::Captured(KeyTrigger {
                modifiers: Vec::new(),
                key,
            });
        }
        Capture::Pending
    }
}

fn modifier_sort_order(key: KeyName) -> u8 {
    match key {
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
    use HotkeyEvent::{Pressed, Released};

    fn state(spec: &str) -> HotkeyState {
        HotkeyState::new(KeyTrigger::parse(spec).unwrap())
    }

    fn key(name: &str) -> KeyName {
        KeyName::parse(name).unwrap()
    }

    fn feed(s: &mut HotkeyState, name: &str, down: bool) -> (Option<HotkeyEvent>, bool) {
        let o = s.on_key(key(name), down, |_| true);
        (o.event, o.swallow)
    }

    #[test]
    fn bare_modifier_presses_once_and_is_not_swallowed() {
        let mut s = state("RightAlt");
        assert_eq!(feed(&mut s, "RightAlt", true), (Some(Pressed), false));
        assert_eq!(feed(&mut s, "RightAlt", true), (None, false));
        assert_eq!(feed(&mut s, "A", true), (None, false));
        assert_eq!(feed(&mut s, "RightAlt", false), (Some(Released), false));
        assert!(s.needs_menu_mask());
    }

    #[test]
    fn dedicated_key_is_swallowed_including_repeats_and_release() {
        let mut s = state("F9");
        assert_eq!(feed(&mut s, "F9", true), (Some(Pressed), true));
        assert_eq!(feed(&mut s, "F9", true), (None, true));
        assert_eq!(feed(&mut s, "F9", false), (Some(Released), true));
        assert!(!s.needs_menu_mask());
    }

    #[test]
    fn bare_typing_key_passes_through() {
        let mut s = state("Space");
        assert_eq!(feed(&mut s, "Space", true), (Some(Pressed), false));
        assert_eq!(feed(&mut s, "Space", false), (Some(Released), false));
    }

    #[test]
    fn combo_swallows_main_key_only_when_modifiers_are_held_first() {
        let mut s = state("Ctrl+Alt+D");
        assert_eq!(feed(&mut s, "D", true), (None, false));
        assert_eq!(feed(&mut s, "D", false), (None, false));
        assert_eq!(feed(&mut s, "Ctrl", true), (None, false));
        assert_eq!(feed(&mut s, "Alt", true), (None, false));
        assert_eq!(feed(&mut s, "D", true), (Some(Pressed), true));
        // Releasing a modifier first ends the hold, but D's release stays hidden.
        assert_eq!(feed(&mut s, "Ctrl", false), (Some(Released), false));
        assert_eq!(feed(&mut s, "D", false), (None, true));
    }

    #[test]
    fn main_key_pressed_before_modifier_activates_without_swallowing() {
        let mut s = state("Ctrl+D");
        assert_eq!(feed(&mut s, "D", true), (None, false));
        assert_eq!(feed(&mut s, "Ctrl", true), (Some(Pressed), false));
        assert_eq!(feed(&mut s, "D", false), (Some(Released), false));
    }

    #[test]
    fn forgets_modifier_whose_release_was_missed() {
        let mut s = state("Super+Space");
        feed(&mut s, "Super", true);
        let o = s.on_key(KeyName::Space, true, |_| false);
        assert_eq!((o.event, o.swallow), (None, false));
    }

    #[test]
    fn tick_releases_after_two_consecutive_misses() {
        let mut s = state("RightCtrl");
        feed(&mut s, "RightCtrl", true);
        assert_eq!(s.tick(|_| false), None);
        assert_eq!(s.tick(|_| true), None);
        assert_eq!(s.tick(|_| false), None);
        assert_eq!(s.tick(|_| false), Some(Released));
    }

    #[test]
    fn tick_trusts_hook_for_swallowed_key() {
        let mut s = state("F9");
        feed(&mut s, "F9", true);
        assert_eq!(s.tick(|_| false), None);
        assert_eq!(s.tick(|_| false), None);
    }

    #[test]
    fn captures_combo_and_bare_modifier() {
        let mut c = CaptureState::new(HashSet::new());
        assert_eq!(c.on_key(key("Alt"), true), Capture::Pending);
        assert_eq!(c.on_key(key("Ctrl"), true), Capture::Pending);
        assert_eq!(
            c.on_key(key("D"), true),
            Capture::Captured(KeyTrigger::parse("Ctrl+Alt+D").unwrap())
        );

        let mut c = CaptureState::new(HashSet::new());
        c.on_key(key("RightAlt"), true);
        assert_eq!(
            c.on_key(key("RightAlt"), false),
            Capture::Captured(KeyTrigger::parse("RightAlt").unwrap())
        );
    }

    #[test]
    fn capture_ignores_preheld_keys_and_cancels_on_escape() {
        let mut c = CaptureState::new(HashSet::from([KeyName::Enter]));
        assert_eq!(c.on_key(KeyName::Enter, true), Capture::Pending);
        assert_eq!(c.on_key(KeyName::Enter, false), Capture::Pending);
        assert_eq!(c.on_key(KeyName::Escape, true), Capture::Cancelled);
    }
}
