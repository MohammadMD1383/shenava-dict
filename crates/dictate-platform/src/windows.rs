//! Windows platform backend blueprint:
//! - Hotkey: `RegisterHotKey` / low-level `WH_KEYBOARD_LL` hook via `windows-sys`
//! - Text injection: `SendInput` with `KEYEVENTF_UNICODE` (native UTF-16 Persian + English)
//! - Notifications: WinRT toast or tray icon

use dictate_core::{Config, DictateError, HotkeyListener, Result, TextInjector};

pub fn create_hotkey_listener(_config: &Config) -> Result<Box<dyn HotkeyListener>> {
    Err(DictateError::Unsupported(
        "Windows hotkey listener not yet implemented (planned: WH_KEYBOARD_LL / RegisterHotKey)"
            .to_string(),
    ))
}

pub fn create_text_injector(_config: &Config) -> Result<Box<dyn TextInjector>> {
    Err(DictateError::Unsupported(
        "Windows text injector not yet implemented (planned: SendInput KEYEVENTF_UNICODE)"
            .to_string(),
    ))
}
