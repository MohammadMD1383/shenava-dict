use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dictate_core::{Config, HotkeyListener, KeyTrigger, Notifier, Result, TextInjector};

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(any(target_os = "macos", test))]
pub mod macos;

pub mod service;

#[derive(Debug, Clone)]
pub struct DiagnosticItem {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

pub fn create_hotkey_listener(config: &Config) -> Result<Box<dyn HotkeyListener>> {
    #[cfg(target_os = "linux")]
    {
        linux::create_hotkey_listener(config)
    }
    #[cfg(target_os = "windows")]
    {
        windows::create_hotkey_listener(config)
    }
    #[cfg(target_os = "macos")]
    {
        macos::create_hotkey_listener(config)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = config;
        Err(dictate_core::DictateError::Unsupported(
            "unsupported operating system".to_string(),
        ))
    }
}

pub fn create_text_injector(config: &Config) -> Result<Box<dyn TextInjector>> {
    #[cfg(target_os = "linux")]
    {
        linux::create_text_injector(config)
    }
    #[cfg(target_os = "windows")]
    {
        windows::create_text_injector(config)
    }
    #[cfg(target_os = "macos")]
    {
        macos::create_text_injector(config)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = config;
        Err(dictate_core::DictateError::Unsupported(
            "unsupported operating system".to_string(),
        ))
    }
}

pub fn create_notifier(config: &Config) -> Arc<dyn Notifier> {
    #[cfg(target_os = "linux")]
    {
        linux::create_notifier(config)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = config;
        Arc::new(dictate_core::traits::NullNotifier)
    }
}

pub fn diagnose_platform() -> Vec<DiagnosticItem> {
    #[cfg(target_os = "linux")]
    {
        linux::diagnose_linux()
    }
    #[cfg(target_os = "macos")]
    {
        macos::diagnose_macos()
    }
    #[cfg(target_os = "windows")]
    {
        windows::diagnose_windows()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        vec![DiagnosticItem {
            label: "Platform".to_string(),
            ok: false,
            detail: format!("{} backend not yet implemented", std::env::consts::OS),
        }]
    }
}

pub fn capture_hotkey_native(cancel: Arc<AtomicBool>) -> Result<Option<KeyTrigger>> {
    #[cfg(target_os = "linux")]
    {
        linux::hotkey_evdev::capture_next_hotkey(cancel)
    }
    #[cfg(target_os = "macos")]
    {
        macos::capture_next_hotkey(cancel)
    }
    #[cfg(target_os = "windows")]
    {
        windows::capture_next_hotkey(cancel)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = cancel;
        Ok(None)
    }
}
