use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use dictate_core::{DictateError, HotkeyEvent, HotkeyListener, KeyName, KeyTrigger, Result};
use evdev::{Device, EventSummary, EventType, KeyCode};
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};

use crate::linux::keymap::{evdev_to_key_name, key_name_to_evdev};

pub const VIRTUAL_KBD_NAME: &str = "shenava-dict-virtual-keyboard";

pub struct EvdevHotkeyListener {
    trigger_key: KeyCode,
    trigger_modifiers: Vec<KeyCode>,
}

impl EvdevHotkeyListener {
    pub fn new(trigger: &KeyTrigger) -> Result<Self> {
        let trigger_key = key_name_to_evdev(trigger.key);
        let trigger_modifiers: Vec<KeyCode> = trigger
            .modifiers
            .iter()
            .map(|m| key_name_to_evdev(*m))
            .collect();

        let watched = watched_keys(trigger_key, &trigger_modifiers);
        let devices = open_keyboard_devices(&watched);
        if devices.is_empty() {
            return Err(DictateError::Hotkey(
                "no readable keyboard devices in /dev/input/event* (user may need to be in 'input' group)"
                    .to_string(),
            ));
        }
        Ok(Self {
            trigger_key,
            trigger_modifiers,
        })
    }

    pub fn has_readable_keyboards() -> bool {
        !open_keyboard_devices(&[KeyCode::KEY_ENTER]).is_empty()
    }
}

impl HotkeyListener for EvdevHotkeyListener {
    fn backend_name(&self) -> &'static str {
        "evdev"
    }

    fn run(self: Box<Self>, tx: Sender<HotkeyEvent>, shutdown: Arc<AtomicBool>) -> Result<()> {
        let watched = watched_keys(self.trigger_key, &self.trigger_modifiers);
        let mut devices = open_keyboard_devices(&watched);
        let mut held_by_dev: HashMap<PathBuf, HashSet<KeyCode>> = HashMap::new();
        let mut active = false;
        let mut ticks_since_rescan = 0u32;

        while !shutdown.load(Ordering::Relaxed) {
            if devices.is_empty() || (!active && ticks_since_rescan >= 20) {
                let fresh = open_keyboard_devices(&watched);
                let old_paths: HashSet<&PathBuf> = devices.iter().map(|(p, _)| p).collect();
                let new_paths: HashSet<&PathBuf> = fresh.iter().map(|(p, _)| p).collect();
                if old_paths != new_paths {
                    devices = fresh;
                    let live: HashSet<PathBuf> = devices.iter().map(|(p, _)| p.clone()).collect();
                    held_by_dev.retain(|p, _| live.contains(p));
                }
                ticks_since_rescan = 0;
            }

            if devices.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(500));
                ticks_since_rescan += 1;
                continue;
            }

            let mut poll_fds: Vec<PollFd<'_>> = devices
                .iter()
                .map(|(_, dev)| {
                    // SAFETY: `dev` outlives `poll_fds` in this loop iteration.
                    let fd = unsafe { BorrowedFd::borrow_raw(dev.as_raw_fd()) };
                    PollFd::new(fd, PollFlags::POLLIN)
                })
                .collect();

            match poll(&mut poll_fds, PollTimeout::from(1000_u16)) {
                Ok(0) => {
                    ticks_since_rescan += 1;
                    continue;
                }
                Ok(_) => {}
                Err(nix::errno::Errno::EINTR) => continue,
                Err(e) => {
                    tracing::warn!("evdev poll error: {e}");
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
            }

            let mut failed_paths: Vec<PathBuf> = Vec::new();
            for (idx, (path, dev)) in devices.iter_mut().enumerate() {
                let revents = poll_fds[idx].revents().unwrap_or(PollFlags::empty());
                if revents.intersects(PollFlags::POLLERR | PollFlags::POLLHUP | PollFlags::POLLNVAL)
                {
                    failed_paths.push(path.clone());
                    continue;
                }
                if !revents.contains(PollFlags::POLLIN) {
                    continue;
                }

                match dev.fetch_events() {
                    Ok(events) => {
                        for ev in events {
                            if let EventSummary::Key(_, key, value) = ev.destructure() {
                                if value == 2 {
                                    continue; // ignore key auto-repeat
                                }
                                let entry = held_by_dev.entry(path.clone()).or_default();
                                if value == 1 {
                                    entry.insert(key);
                                } else if value == 0 {
                                    entry.remove(&key);
                                }

                                let is_held =
                                    |k: KeyCode| held_by_dev.values().any(|s| s.contains(&k));
                                let now_active = is_held(self.trigger_key)
                                    && self.trigger_modifiers.iter().all(|&m| is_held(m));

                                if now_active && !active {
                                    active = true;
                                    if tx.send(HotkeyEvent::Pressed).is_err() {
                                        return Ok(());
                                    }
                                } else if !now_active && active {
                                    active = false;
                                    if tx.send(HotkeyEvent::Released).is_err() {
                                        return Ok(());
                                    }
                                }
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        tracing::debug!("evdev read error (device may have disconnected): {e}");
                        failed_paths.push(path.clone());
                    }
                }
            }

            if !failed_paths.is_empty() {
                for p in &failed_paths {
                    held_by_dev.remove(p);
                }
                devices.retain(|(p, _)| !failed_paths.contains(p));
                // Re-evaluate active state ONLY against remaining devices so an unrelated
                // device disconnect never aborts an active hold on a healthy keyboard.
                let is_held = |k: KeyCode| held_by_dev.values().any(|s| s.contains(&k));
                let now_active =
                    is_held(self.trigger_key) && self.trigger_modifiers.iter().all(|&m| is_held(m));
                if active && !now_active {
                    active = false;
                    let _ = tx.send(HotkeyEvent::Released);
                }
                if !active {
                    devices = open_keyboard_devices(&watched);
                    let live: HashSet<PathBuf> = devices.iter().map(|(p, _)| p.clone()).collect();
                    held_by_dev.retain(|p, _| live.contains(p));
                }
            }
        }

        Ok(())
    }
}

fn watched_keys(trigger_key: KeyCode, trigger_modifiers: &[KeyCode]) -> Vec<KeyCode> {
    let mut keys = Vec::with_capacity(1 + trigger_modifiers.len());
    keys.push(trigger_key);
    for &m in trigger_modifiers {
        if !keys.contains(&m) {
            keys.push(m);
        }
    }
    keys
}

fn open_keyboard_devices(target_keys: &[KeyCode]) -> Vec<(PathBuf, Device)> {
    let Ok(entries) = fs::read_dir("/dev/input") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("event") {
            continue;
        }
        let Ok(dev) = Device::open(&path) else {
            continue;
        };
        if dev.name() == Some(VIRTUAL_KBD_NAME) {
            continue;
        }
        if !dev.supported_events().contains(EventType::KEY) {
            continue;
        }
        let Some(keys) = dev.supported_keys() else {
            continue;
        };
        if !target_keys.iter().any(|&k| keys.contains(k)) {
            continue;
        }
        if set_nonblocking(dev.as_fd()).is_ok() {
            out.push((path, dev));
        }
    }
    out
}

fn set_nonblocking(fd: BorrowedFd<'_>) -> std::io::Result<()> {
    let flags = fcntl(fd, FcntlArg::F_GETFL)?;
    let new_flags = OFlag::from_bits_truncate(flags) | OFlag::O_NONBLOCK;
    fcntl(fd, FcntlArg::F_SETFL(new_flags))?;
    Ok(())
}

fn is_modifier_key(k: KeyName) -> bool {
    matches!(
        k,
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

fn modifier_sort_order(k: KeyName) -> u8 {
    match k {
        KeyName::LeftCtrl | KeyName::RightCtrl => 0,
        KeyName::LeftAlt | KeyName::RightAlt => 1,
        KeyName::LeftShift | KeyName::RightShift => 2,
        KeyName::LeftSuper | KeyName::RightSuper => 3,
        _ => 4,
    }
}

/// Captures the next key press or modifier-only tap from `/dev/input/event*`.
/// Returns `Ok(None)` if no readable keyboards exist, `Escape` is pressed, or `cancel` is set.
pub fn capture_next_hotkey(cancel: Arc<AtomicBool>) -> Result<Option<KeyTrigger>> {
    let mut devices = open_keyboard_devices(&[KeyCode::KEY_ENTER]);
    if devices.is_empty() {
        return Ok(None);
    }

    let mut held_modifiers: HashSet<KeyName> = HashSet::new();

    while !cancel.load(Ordering::Relaxed) {
        let mut poll_fds: Vec<PollFd<'_>> = devices
            .iter()
            .map(|(_, dev)| {
                // SAFETY: `dev` outlives `poll_fds` in this loop iteration.
                let fd = unsafe { BorrowedFd::borrow_raw(dev.as_raw_fd()) };
                PollFd::new(fd, PollFlags::POLLIN)
            })
            .collect();

        match poll(&mut poll_fds, PollTimeout::from(100_u16)) {
            Ok(0) => continue,
            Ok(_) => {}
            Err(nix::errno::Errno::EINTR) => continue,
            Err(e) => {
                return Err(DictateError::Hotkey(format!(
                    "evdev capture poll error: {e}"
                )));
            }
        }

        for (idx, (_, dev)) in devices.iter_mut().enumerate() {
            let revents = poll_fds[idx].revents().unwrap_or(PollFlags::empty());
            if !revents.contains(PollFlags::POLLIN) {
                continue;
            }
            if let Ok(events) = dev.fetch_events() {
                for ev in events {
                    if let EventSummary::Key(_, key, value) = ev.destructure() {
                        if value == 2 {
                            continue;
                        }
                        let Some(kname) = evdev_to_key_name(key) else {
                            continue;
                        };
                        if value == 1 {
                            if kname == KeyName::Escape && held_modifiers.is_empty() {
                                return Ok(None);
                            }
                            if is_modifier_key(kname) {
                                held_modifiers.insert(kname);
                            } else {
                                let mut mods: Vec<KeyName> =
                                    held_modifiers.iter().copied().collect();
                                mods.sort_by_key(|m| modifier_sort_order(*m));
                                return Ok(Some(KeyTrigger {
                                    modifiers: mods,
                                    key: kname,
                                }));
                            }
                        } else if value == 0 && is_modifier_key(kname) {
                            held_modifiers.remove(&kname);
                            if held_modifiers.is_empty() {
                                return Ok(Some(KeyTrigger {
                                    modifiers: Vec::new(),
                                    key: kname,
                                }));
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(None)
}

#[cfg(test)]
mod pure_logic_tests {
    use super::*;

    #[test]
    fn watched_keys_put_the_trigger_first_without_duplicates() {
        let keys = watched_keys(
            KeyCode::KEY_SPACE,
            &[
                KeyCode::KEY_LEFTCTRL,
                KeyCode::KEY_SPACE,
                KeyCode::KEY_LEFTCTRL,
            ],
        );
        assert_eq!(keys, vec![KeyCode::KEY_SPACE, KeyCode::KEY_LEFTCTRL]);
    }

    #[test]
    fn captured_modifiers_sort_ctrl_alt_shift_super() {
        let mut mods = vec![
            KeyName::RightSuper,
            KeyName::LeftShift,
            KeyName::RightAlt,
            KeyName::LeftCtrl,
        ];
        assert!(mods.iter().all(|&m| is_modifier_key(m)));
        mods.sort_by_key(|&m| modifier_sort_order(m));
        assert_eq!(
            mods,
            vec![
                KeyName::LeftCtrl,
                KeyName::RightAlt,
                KeyName::LeftShift,
                KeyName::RightSuper,
            ]
        );
        assert!(!is_modifier_key(KeyName::CapsLock));
        assert!(!is_modifier_key(KeyName::Space));
    }
}
