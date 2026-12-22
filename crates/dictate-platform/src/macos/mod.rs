//! macOS platform backend:
//! - Hotkey: listen-only `CGEventTap` on its own `CFRunLoop` (requires Input Monitoring)
//! - Text injection: `CGEventKeyboardSetUnicodeString` + `CGEventPost` (requires Accessibility)
//!
//! The key mapping, press-and-hold state machine and text chunking are platform independent
//! and are also compiled for tests on other systems.

// Off macOS only the tests use the pure modules.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

mod keys;
mod state;
mod text;

#[cfg(target_os = "macos")]
mod ffi;
#[cfg(target_os = "macos")]
mod hotkey;
#[cfg(target_os = "macos")]
mod inject;
#[cfg(target_os = "macos")]
mod tap;

#[cfg(target_os = "macos")]
pub use backend::{
    capture_next_hotkey, create_hotkey_listener, create_text_injector, diagnose_macos,
};

#[cfg(target_os = "macos")]
mod backend {
    use dictate_core::{Config, DictateError, HotkeyListener, Result, TextInjector};

    use super::ffi;
    use super::hotkey::EventTapHotkeyListener;
    pub use super::hotkey::capture_next_hotkey;
    use super::inject::UnicodeInjector;
    use crate::DiagnosticItem;

    pub fn create_hotkey_listener(config: &Config) -> Result<Box<dyn HotkeyListener>> {
        let trigger = config.parsed_hotkey()?;
        match config.hotkey.backend.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Box::new(EventTapHotkeyListener::new(&trigger)?)),
            other => Err(DictateError::Config(format!(
                "hotkey.backend '{other}' is not available on macOS (use \"auto\")"
            ))),
        }
    }

    pub fn create_text_injector(config: &Config) -> Result<Box<dyn TextInjector>> {
        match config.injector.backend.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Box::new(UnicodeInjector::new()?)),
            other => Err(DictateError::Config(format!(
                "injector.backend '{other}' is not available on macOS (use \"auto\")"
            ))),
        }
    }

    pub fn diagnose_macos() -> Vec<DiagnosticItem> {
        let listen = ffi::can_listen_events();
        let post = ffi::can_post_events();
        vec![
            DiagnosticItem {
                label: "Hotkey: Input Monitoring permission".to_string(),
                ok: listen,
                detail: if listen {
                    "granted".to_string()
                } else {
                    super::hotkey::INPUT_MONITORING_HELP.to_string()
                },
            },
            DiagnosticItem {
                label: "Injector: Accessibility permission".to_string(),
                ok: post,
                detail: if post {
                    "granted".to_string()
                } else {
                    super::inject::ACCESSIBILITY_HELP.to_string()
                },
            },
        ]
    }
}
