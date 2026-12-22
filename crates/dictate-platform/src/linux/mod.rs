pub mod clipboard;
pub mod hotkey_evdev;
pub mod hotkey_portal;
pub mod inject_cli;
pub mod inject_ibus;
pub mod inject_portal;
pub mod inject_uinput;
pub mod keymap;
pub mod notify;
pub mod portal_common;

use std::sync::Arc;

use dictate_core::{Config, DictateError, HotkeyListener, Notifier, Result, TextInjector};

use crate::DiagnosticItem;
use crate::linux::clipboard::{has_wl_copy, has_xclip, is_wayland_session};
use crate::linux::hotkey_evdev::EvdevHotkeyListener;
use crate::linux::hotkey_portal::PortalHotkeyListener;
use crate::linux::inject_cli::{
    ClipboardOnlyInjector, WtypeInjector, XdotoolInjector, has_wtype, has_xdotool,
};
use crate::linux::inject_ibus::{IBusInjector, probe_ibus_connection};
use crate::linux::inject_portal::PortalInjector;
use crate::linux::inject_uinput::UinputInjector;
use crate::linux::notify::NotifySendNotifier;

pub fn create_hotkey_listener(config: &Config) -> Result<Box<dyn HotkeyListener>> {
    let trigger = config.parsed_hotkey()?;
    match config.hotkey.backend.trim().to_ascii_lowercase().as_str() {
        "auto" => {
            if EvdevHotkeyListener::has_readable_keyboards() {
                match EvdevHotkeyListener::new(&trigger) {
                    Ok(l) => return Ok(Box::new(l)),
                    Err(e) => tracing::debug!("evdev hotkey unavailable: {e}"),
                }
            }
            if PortalHotkeyListener::is_available() {
                return Ok(Box::new(PortalHotkeyListener::new(&trigger)));
            }
            Err(DictateError::Hotkey(
                "no hotkey backend available (neither readable /dev/input/event* nor GlobalShortcuts portal)"
                    .to_string(),
            ))
        }
        "evdev" => Ok(Box::new(EvdevHotkeyListener::new(&trigger)?)),
        "portal" => Ok(Box::new(PortalHotkeyListener::new(&trigger))),
        other => Err(DictateError::Config(format!(
            "unknown hotkey.backend '{other}' (expected auto, evdev, or portal)"
        ))),
    }
}

fn create_fallback_injector(
    config: &Config,
    notifier: Arc<dyn Notifier>,
) -> Result<Box<dyn TextInjector>> {
    if UinputInjector::is_available() && (has_wl_copy() || has_xclip()) {
        match UinputInjector::new(&config.injector) {
            Ok(inj) => return Ok(Box::new(inj)),
            Err(e) => tracing::warn!("uinput injector failed: {e}"),
        }
    }
    if is_wayland_session() && has_wl_copy() && PortalInjector::is_available() {
        match PortalInjector::new(&config.injector) {
            Ok(inj) => return Ok(Box::new(inj)),
            Err(e) => tracing::warn!("RemoteDesktop portal injector failed: {e}"),
        }
    }
    if is_wayland_session() && has_wtype() {
        return Ok(Box::new(WtypeInjector));
    }
    if !is_wayland_session() && has_xdotool() && has_xclip() {
        return Ok(Box::new(XdotoolInjector::new(&config.injector)?));
    }
    if has_wl_copy() || has_xclip() {
        return Ok(Box::new(ClipboardOnlyInjector::new(notifier)));
    }
    Err(DictateError::Injector(
        "no text injection backend available (install wl-clipboard or xclip)".to_string(),
    ))
}

pub fn create_text_injector(config: &Config) -> Result<Box<dyn TextInjector>> {
    let notifier = create_notifier(config);
    match config.injector.backend.trim().to_ascii_lowercase().as_str() {
        "auto" => {
            let fallback = create_fallback_injector(config, Arc::clone(&notifier)).ok();
            if IBusInjector::is_available() {
                match IBusInjector::new(fallback) {
                    Ok(inj) => return Ok(Box::new(inj)),
                    Err(e) => tracing::warn!("IBus injector unavailable ({e}), using fallback"),
                }
            }
            create_fallback_injector(config, notifier)
        }
        "ibus" => {
            let fallback = create_fallback_injector(config, notifier).ok();
            Ok(Box::new(IBusInjector::new(fallback)?))
        }
        "uinput" => Ok(Box::new(UinputInjector::new(&config.injector)?)),
        "portal" => Ok(Box::new(PortalInjector::new(&config.injector)?)),
        "wtype" => Ok(Box::new(WtypeInjector)),
        "xdotool" => Ok(Box::new(XdotoolInjector::new(&config.injector)?)),
        "clipboard" => Ok(Box::new(ClipboardOnlyInjector::new(notifier))),
        other => Err(DictateError::Config(format!(
            "unknown injector.backend '{other}'"
        ))),
    }
}

pub fn create_notifier(config: &Config) -> Arc<dyn Notifier> {
    Arc::new(NotifySendNotifier::new(config.notifications.enabled))
}

pub fn diagnose_linux() -> Vec<DiagnosticItem> {
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".to_string());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "unknown".to_string());

    let evdev_ok = EvdevHotkeyListener::has_readable_keyboards();
    let uinput_ok = UinputInjector::is_available();
    let gs_portal = PortalHotkeyListener::is_available();
    let rd_portal = PortalInjector::is_available();
    let wl_copy_ok = has_wl_copy();
    let xclip_ok = has_xclip();
    let wtype_ok = has_wtype();
    let xdotool_ok = has_xdotool();
    let ibus_probe = probe_ibus_connection();

    vec![
        DiagnosticItem {
            label: "Session".to_string(),
            ok: true,
            detail: format!("{session} ({desktop})"),
        },
        DiagnosticItem {
            label: "Hotkey: evdev (/dev/input)".to_string(),
            ok: evdev_ok,
            detail: if evdev_ok {
                "readable keyboard devices found".to_string()
            } else {
                "not readable (run `sudo ./scripts/install-udev.sh` + re-login for RightAlt)"
                    .to_string()
            },
        },
        DiagnosticItem {
            label: "Hotkey: XDG GlobalShortcuts portal".to_string(),
            ok: gs_portal,
            detail: if gs_portal {
                "available (supports combos/function keys; not bare modifiers like RightAlt)"
                    .to_string()
            } else {
                "not available".to_string()
            },
        },
        DiagnosticItem {
            label: "Injector: IBus direct typing (no clipboard)".to_string(),
            ok: ibus_probe.is_ok(),
            detail: match ibus_probe {
                Ok(msg) => msg,
                Err(e) => format!("unavailable ({e})"),
            },
        },
        DiagnosticItem {
            label: "Injector: uinput (/dev/uinput)".to_string(),
            ok: uinput_ok,
            detail: if uinput_ok {
                "writable".to_string()
            } else {
                "not writable (run scripts/install-udev.sh for zero-popup fallback)".to_string()
            },
        },
        DiagnosticItem {
            label: "Injector: XDG RemoteDesktop portal".to_string(),
            ok: rd_portal,
            detail: if rd_portal {
                "available".to_string()
            } else {
                "not available".to_string()
            },
        },
        DiagnosticItem {
            label: "Clipboard: wl-copy / wl-paste".to_string(),
            ok: wl_copy_ok,
            detail: if wl_copy_ok {
                "installed".to_string()
            } else {
                "missing".to_string()
            },
        },
        DiagnosticItem {
            label: "Fallback tools (xclip / wtype / xdotool)".to_string(),
            ok: xclip_ok || wtype_ok || xdotool_ok,
            detail: format!("xclip={xclip_ok}, wtype={wtype_ok}, xdotool={xdotool_ok}"),
        },
    ]
}
