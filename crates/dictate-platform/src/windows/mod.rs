//! Windows platform backend:
//! - Hotkey: low-level `WH_KEYBOARD_LL` hook with its own message loop.
//! - Text injection: `SendInput` with `KEYEVENTF_UNICODE` (UTF-16, Persian + English).
//! - Notifications: not implemented (the shared `NullNotifier` is used).
//!
//! Limitations imposed by Windows (UIPI): a non-elevated process can neither observe
//! the keyboard while an elevated window has focus nor type into it.

mod hook;
mod inject;
mod keymap;
mod state;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dictate_core::{Config, HotkeyListener, KeyTrigger, Result, TextInjector};

use crate::DiagnosticItem;

pub fn create_hotkey_listener(config: &Config) -> Result<Box<dyn HotkeyListener>> {
    let trigger = config.parsed_hotkey()?;
    if !config.hotkey.backend.eq_ignore_ascii_case("auto") {
        tracing::warn!(
            backend = %config.hotkey.backend,
            "hotkey.backend is Linux-only; using the Windows keyboard hook"
        );
    }
    Ok(Box::new(hook::WindowsHotkeyListener::new(trigger)))
}

pub fn create_text_injector(config: &Config) -> Result<Box<dyn TextInjector>> {
    if !config.injector.backend.eq_ignore_ascii_case("auto") {
        tracing::warn!(
            backend = %config.injector.backend,
            "injector.backend is Linux-only; using Windows SendInput"
        );
    }
    Ok(Box::new(inject::SendInputInjector))
}

/// Captures the next key press or modifier-only tap.
/// Returns `Ok(None)` if `Escape` is pressed or `cancel` is set.
pub fn capture_next_hotkey(cancel: Arc<AtomicBool>) -> Result<Option<KeyTrigger>> {
    hook::capture_next_hotkey(cancel)
}

pub fn diagnose_windows() -> Vec<DiagnosticItem> {
    let probe = hook::probe();
    vec![
        DiagnosticItem {
            label: "Hotkey: low-level keyboard hook".to_string(),
            ok: probe.is_ok(),
            detail: match probe {
                Ok(()) => "available".to_string(),
                Err(e) => e.to_string(),
            },
        },
        DiagnosticItem {
            label: "Injector: SendInput (Unicode typing)".to_string(),
            ok: true,
            detail: "available; elevated (administrator) windows require running \
                     shenava-dict elevated too"
                .to_string(),
        },
    ]
}
