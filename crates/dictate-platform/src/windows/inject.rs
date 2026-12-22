//! Text injection with `SendInput` and `KEYEVENTF_UNICODE`.

use std::time::Duration;

use dictate_core::{DictateError, KeyName, Result, TextInjector};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VK_BACK, VK_RETURN, VK_TAB,
};

use super::hook;
use super::keymap::{opens_menu_on_release, virtual_key};

/// Unassigned virtual key: tapping it while Alt/Win is held stops the release
/// from opening a menu bar or the Start menu.
const VK_MENU_MASK: u16 = 0xE8;
const SCAN_BACKSPACE: u16 = 0x0E;
const SCAN_TAB: u16 = 0x0F;
const SCAN_ENTER: u16 = 0x1C;
/// Upper bound on events per `SendInput` call.
const MAX_BATCH: usize = 64;

const MODIFIERS: [KeyName; 8] = [
    KeyName::LeftCtrl,
    KeyName::RightCtrl,
    KeyName::LeftShift,
    KeyName::RightShift,
    KeyName::LeftAlt,
    KeyName::RightAlt,
    KeyName::LeftSuper,
    KeyName::RightSuper,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stroke {
    vk: u16,
    scan: u16,
    flags: u32,
}

fn tap(vk: u16, scan: u16, flags: u32) -> [Stroke; 2] {
    [
        Stroke { vk, scan, flags },
        Stroke {
            vk,
            scan,
            flags: flags | KEYEVENTF_KEYUP,
        },
    ]
}

/// One group of strokes per `char`, so a surrogate pair is never split across batches.
fn text_groups(text: &str) -> Vec<Vec<Stroke>> {
    text.chars()
        .filter(|&c| c != '\r')
        .map(|c| match c {
            '\n' => tap(VK_RETURN, SCAN_ENTER, 0).to_vec(),
            '\t' => tap(VK_TAB, SCAN_TAB, 0).to_vec(),
            _ => c
                .encode_utf16(&mut [0u16; 2])
                .iter()
                .flat_map(|&unit| tap(0, unit, KEYEVENTF_UNICODE))
                .collect(),
        })
        .collect()
}

fn backspace_groups(count: usize) -> Vec<Vec<Stroke>> {
    vec![tap(VK_BACK, SCAN_BACKSPACE, 0).to_vec(); count]
}

/// Key-up events for the modifiers in `down`.
fn release_group(down: &[KeyName]) -> Vec<Stroke> {
    let mut out = Vec::new();
    if down.iter().copied().any(opens_menu_on_release) {
        out.extend(tap(VK_MENU_MASK, 0, 0));
    }
    out.extend(down.iter().map(|&key| {
        let extended = matches!(
            key,
            KeyName::RightCtrl | KeyName::RightAlt | KeyName::LeftSuper | KeyName::RightSuper
        );
        Stroke {
            vk: virtual_key(key),
            scan: 0,
            flags: KEYEVENTF_KEYUP | if extended { KEYEVENTF_EXTENDEDKEY } else { 0 },
        }
    }));
    out
}

fn batches(groups: Vec<Vec<Stroke>>, max: usize) -> Vec<Vec<Stroke>> {
    let mut out: Vec<Vec<Stroke>> = Vec::new();
    for group in groups {
        match out.last_mut() {
            Some(batch) if batch.len() + group.len() <= max => batch.extend(group),
            _ => out.push(group),
        }
    }
    out
}

fn send(strokes: &[Stroke]) -> Result<()> {
    if strokes.is_empty() {
        return Ok(());
    }
    let inputs: Vec<INPUT> = strokes
        .iter()
        .map(|s| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: s.vk,
                    wScan: s.scan,
                    dwFlags: s.flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
        .collect();
    // SAFETY: `inputs` is a valid array of `inputs.len()` INPUT structures.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if sent as usize != inputs.len() {
        return Err(DictateError::Injector(format!(
            "SendInput inserted {sent} of {} events: {}",
            inputs.len(),
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

/// Taps the unassigned mask key; see [`VK_MENU_MASK`].
pub(super) fn send_menu_mask() -> Result<()> {
    send(&tap(VK_MENU_MASK, 0, 0))
}

/// Logically releases held modifiers (the user may still hold a hotkey combo),
/// which would otherwise turn Backspace into word-delete and text into shortcuts.
/// They are deliberately not re-pressed: that could leave a key stuck down.
fn release_held_modifiers() -> Result<()> {
    let down: Vec<KeyName> = MODIFIERS
        .into_iter()
        // SAFETY: GetAsyncKeyState has no preconditions.
        .filter(|&k| unsafe { GetAsyncKeyState(i32::from(virtual_key(k))) } < 0)
        .collect();
    if down.is_empty() {
        return Ok(());
    }
    hook::note_forced_release(&down);
    send(&release_group(&down))
}

fn send_groups(groups: Vec<Vec<Stroke>>) -> Result<()> {
    if groups.is_empty() {
        return Ok(());
    }
    release_held_modifiers()?;
    for (i, batch) in batches(groups, MAX_BATCH).iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        send(batch)?;
    }
    Ok(())
}

/// Types directly into the focused window. Live autocorrect uses the default
/// (no preedit) path: the controller diffs text and calls `delete_chars`.
pub(super) struct SendInputInjector;

impl TextInjector for SendInputInjector {
    fn backend_name(&self) -> &'static str {
        "sendinput"
    }

    /// One Backspace per `char`; Windows controls delete a surrogate pair at once.
    fn delete_chars(&mut self, count: usize) -> Result<()> {
        send_groups(backspace_groups(count))
    }

    fn inject_text(&mut self, text: &str) -> Result<()> {
        send_groups(text_groups(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(groups: &[Vec<Stroke>]) -> Vec<u16> {
        groups
            .iter()
            .flatten()
            .filter(|s| s.flags == KEYEVENTF_UNICODE)
            .map(|s| s.scan)
            .collect()
    }

    #[test]
    fn encodes_persian_zwnj_and_surrogate_pairs() {
        let text = "می\u{200c}روم 😀";
        let groups = text_groups(text);
        assert_eq!(groups.len(), text.chars().count());
        assert_eq!(units(&groups), text.encode_utf16().collect::<Vec<_>>());
        assert_eq!(groups.last().unwrap().len(), 4);
        assert!(groups.iter().flatten().all(|s| s.vk == 0));
    }

    #[test]
    fn maps_control_characters_to_keys() {
        let groups = text_groups("\r\n\t");
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], tap(VK_RETURN, SCAN_ENTER, 0));
        assert_eq!(groups[1], tap(VK_TAB, SCAN_TAB, 0));
    }

    #[test]
    fn batches_keep_groups_whole() {
        let out = batches(text_groups("a😀😀"), 6);
        assert_eq!(out.iter().map(Vec::len).collect::<Vec<_>>(), vec![6, 4]);
        assert_eq!(batches(backspace_groups(100), MAX_BATCH).len(), 4);
        assert!(batches(Vec::new(), MAX_BATCH).is_empty());
    }

    #[test]
    fn releasing_alt_is_masked_but_ctrl_is_not() {
        assert_eq!(release_group(&[KeyName::LeftCtrl]).len(), 1);
        let alt = release_group(&[KeyName::RightAlt]);
        assert_eq!(alt[0].vk, VK_MENU_MASK);
        assert_eq!(alt[2].flags, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY);
    }
}
