//! macOS platform backend blueprint:
//! - Hotkey: `CGEventTapCreate` (requires Accessibility / Input Monitoring permission)
//! - Text injection: `CGEventKeyboardSetUnicodeString` + `CGEventPost` / `NSPasteboard` + Cmd+V
//! - Notifications: `NSUserNotification` / `osascript`

use dictate_core::{Config, DictateError, HotkeyListener, Result, TextInjector};

pub fn create_hotkey_listener(_config: &Config) -> Result<Box<dyn HotkeyListener>> {
    Err(DictateError::Unsupported(
        "macOS hotkey listener not yet implemented (planned: CGEventTap)".to_string(),
    ))
}

pub fn create_text_injector(_config: &Config) -> Result<Box<dyn TextInjector>> {
    Err(DictateError::Unsupported(
        "macOS text injector not yet implemented (planned: CGEventKeyboardSetUnicodeString)"
            .to_string(),
    ))
}
