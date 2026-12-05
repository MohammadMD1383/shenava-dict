use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dictate_core::{DictateError, Result};

const MAX_SNAPSHOT_BYTES: usize = 5 * 1024 * 1024;

static CLIPBOARD_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
struct SelectionData {
    mime: String,
    bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ClipboardSnapshot {
    is_wayland: bool,
    clipboard: Option<SelectionData>,
    primary: Option<SelectionData>,
}

pub fn has_wl_copy() -> bool {
    which_exists("wl-copy") && which_exists("wl-paste")
}

pub fn has_xclip() -> bool {
    which_exists("xclip")
}

pub fn is_wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn which_exists(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file())
    })
}

pub fn capture_snapshot() -> ClipboardSnapshot {
    let is_wayland = is_wayland_session() && has_wl_copy();
    if is_wayland {
        ClipboardSnapshot {
            is_wayland: true,
            clipboard: capture_wayland_selection(false),
            primary: capture_wayland_selection(true),
        }
    } else if has_xclip() {
        ClipboardSnapshot {
            is_wayland: false,
            clipboard: capture_x11_selection("clipboard"),
            primary: capture_x11_selection("primary"),
        }
    } else {
        ClipboardSnapshot {
            is_wayland: false,
            clipboard: None,
            primary: None,
        }
    }
}

/// Writes UTF-8 `text` to BOTH CLIPBOARD and PRIMARY selections so `Shift+Insert`
/// works in terminals (e.g. Kitty) as well as GTK/Qt/browser apps.
pub fn set_text_both(text: &str) -> Result<u64> {
    let generation = CLIPBOARD_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let bytes = text.as_bytes();

    if is_wayland_session() && has_wl_copy() {
        run_wl_copy(false, "text/plain;charset=utf-8", bytes)?;
        let _ = run_wl_copy(true, "text/plain;charset=utf-8", bytes);
        return Ok(generation);
    }
    if has_xclip() {
        run_xclip("clipboard", "UTF8_STRING", bytes)?;
        let _ = run_xclip("primary", "UTF8_STRING", bytes);
        return Ok(generation);
    }

    Err(DictateError::Injector(
        "neither wl-copy (Wayland) nor xclip (X11) is installed".to_string(),
    ))
}

pub fn schedule_restore(snapshot: ClipboardSnapshot, generation: u64, delay: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        if CLIPBOARD_GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        if snapshot.is_wayland {
            restore_wayland_selection(false, snapshot.clipboard);
            restore_wayland_selection(true, snapshot.primary);
        } else if has_xclip() {
            restore_x11_selection("clipboard", snapshot.clipboard);
            restore_x11_selection("primary", snapshot.primary);
        }
    });
}

fn capture_wayland_selection(primary: bool) -> Option<SelectionData> {
    let mut list_cmd = Command::new("wl-paste");
    if primary {
        list_cmd.arg("--primary");
    }
    list_cmd.arg("--list-types");
    let types_out = list_cmd.output().ok()?;
    if !types_out.status.success() {
        return None;
    }
    let types_str = String::from_utf8_lossy(&types_out.stdout);
    let types: Vec<&str> = types_str
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if types.is_empty() {
        return None;
    }

    let preferred = [
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "image/png",
    ];
    let mime = preferred
        .iter()
        .find(|p| types.contains(p))
        .copied()
        .unwrap_or(types[0]);

    let mut cmd = Command::new("wl-paste");
    if primary {
        cmd.arg("--primary");
    }
    cmd.args(["--no-newline", "--type", mime]);
    let out = cmd.output().ok()?;
    if !out.status.success() || out.stdout.len() > MAX_SNAPSHOT_BYTES {
        return None;
    }
    Some(SelectionData {
        mime: mime.to_string(),
        bytes: out.stdout,
    })
}

fn restore_wayland_selection(primary: bool, data: Option<SelectionData>) {
    match data {
        Some(sel) => {
            let _ = run_wl_copy(primary, &sel.mime, &sel.bytes);
        }
        None => {
            let mut cmd = Command::new("wl-copy");
            if primary {
                cmd.arg("--primary");
            }
            cmd.arg("--clear")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let _ = cmd.status();
        }
    }
}

/// CRITICAL: `wl-copy` forks a background daemon that inherits stdout/stderr.
/// We must redirect stdout/stderr to `Stdio::null()`, write to stdin, drop stdin, and `.wait()`.
fn run_wl_copy(primary: bool, mime: &str, bytes: &[u8]) -> Result<()> {
    let mut cmd = Command::new("wl-copy");
    if primary {
        cmd.arg("--primary");
    }
    cmd.args(["--type", mime])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| DictateError::Injector(format!("failed to spawn wl-copy: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes)?;
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(DictateError::Injector(format!(
            "wl-copy exited with status {status}"
        )));
    }
    Ok(())
}

fn capture_x11_selection(selection: &str) -> Option<SelectionData> {
    let out = Command::new("xclip")
        .args(["-o", "-selection", selection, "-t", "UTF8_STRING"])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.len() > MAX_SNAPSHOT_BYTES {
        return None;
    }
    Some(SelectionData {
        mime: "UTF8_STRING".to_string(),
        bytes: out.stdout,
    })
}

fn restore_x11_selection(selection: &str, data: Option<SelectionData>) {
    if let Some(sel) = data {
        let _ = run_xclip(selection, &sel.mime, &sel.bytes);
    }
}

fn run_xclip(selection: &str, target: &str, bytes: &[u8]) -> Result<()> {
    let mut child = Command::new("xclip")
        .args(["-i", "-selection", selection, "-t", target])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| DictateError::Injector(format!("failed to spawn xclip: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes)?;
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(DictateError::Injector(format!(
            "xclip exited with status {status}"
        )));
    }
    Ok(())
}
