use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use dictate_core::{DictateError, InjectorConfig, Notifier, PasteShortcut, Result, TextInjector};

use crate::linux::clipboard;

pub fn has_wtype() -> bool {
    which_exists("wtype")
}

pub fn has_xdotool() -> bool {
    which_exists("xdotool")
}

fn which_exists(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file())
    })
}

pub struct WtypeInjector;

impl TextInjector for WtypeInjector {
    fn backend_name(&self) -> &'static str {
        "wtype"
    }

    fn delete_chars(&mut self, count: usize) -> Result<()> {
        if count == 0 {
            return Ok(());
        }
        let mut cmd = Command::new("wtype");
        for _ in 0..count {
            cmd.args(["-k", "BackSpace"]);
        }
        let status = cmd
            .status()
            .map_err(|e| DictateError::Injector(format!("failed to run wtype: {e}")))?;
        if !status.success() {
            return Err(DictateError::Injector(format!(
                "wtype exited with status {status}"
            )));
        }
        Ok(())
    }

    fn inject_text(&mut self, text: &str) -> Result<()> {
        let status = Command::new("wtype")
            .arg("--")
            .arg(text)
            .status()
            .map_err(|e| DictateError::Injector(format!("failed to run wtype: {e}")))?;
        if !status.success() {
            return Err(DictateError::Injector(format!(
                "wtype exited with status {status}"
            )));
        }
        Ok(())
    }
}

pub struct XdotoolInjector {
    shortcut: PasteShortcut,
    restore_clipboard: bool,
    paste_delay: Duration,
    restore_delay: Duration,
}

impl XdotoolInjector {
    pub fn new(config: &InjectorConfig) -> Result<Self> {
        Ok(Self {
            shortcut: PasteShortcut::parse(&config.paste_shortcut)?,
            restore_clipboard: config.restore_clipboard,
            paste_delay: Duration::from_millis(config.paste_delay_ms),
            restore_delay: Duration::from_millis(config.restore_delay_ms),
        })
    }
}

impl TextInjector for XdotoolInjector {
    fn backend_name(&self) -> &'static str {
        "xdotool"
    }

    fn delete_chars(&mut self, count: usize) -> Result<()> {
        if count == 0 {
            return Ok(());
        }
        let status = Command::new("xdotool")
            .args([
                "key",
                "--clearmodifiers",
                "--repeat",
                &count.to_string(),
                "BackSpace",
            ])
            .status()
            .map_err(|e| DictateError::Injector(format!("failed to run xdotool: {e}")))?;
        if !status.success() {
            return Err(DictateError::Injector(format!(
                "xdotool exited with status {status}"
            )));
        }
        Ok(())
    }

    fn inject_text(&mut self, text: &str) -> Result<()> {
        let snapshot = if self.restore_clipboard {
            Some(clipboard::capture_snapshot())
        } else {
            None
        };

        let generation = clipboard::set_text_both(text)?;
        std::thread::sleep(self.paste_delay);

        let combo = match self.shortcut {
            PasteShortcut::ShiftInsert => "Shift+Insert",
            PasteShortcut::CtrlV => "ctrl+v",
            PasteShortcut::CtrlShiftV => "ctrl+shift+v",
        };
        let status = Command::new("xdotool")
            .args(["key", "--clearmodifiers", combo])
            .status()
            .map_err(|e| DictateError::Injector(format!("failed to run xdotool: {e}")))?;
        if !status.success() {
            return Err(DictateError::Injector(format!(
                "xdotool exited with status {status}"
            )));
        }

        if let Some(snap) = snapshot {
            clipboard::schedule_restore(snap, generation, self.restore_delay);
        }
        Ok(())
    }
}

pub struct ClipboardOnlyInjector {
    notifier: Arc<dyn Notifier>,
}

impl ClipboardOnlyInjector {
    pub fn new(notifier: Arc<dyn Notifier>) -> Self {
        Self { notifier }
    }
}

impl TextInjector for ClipboardOnlyInjector {
    fn backend_name(&self) -> &'static str {
        "clipboard"
    }

    fn inject_text(&mut self, text: &str) -> Result<()> {
        clipboard::set_text_both(text)?;
        self.notifier.notify(
            "Copied to clipboard",
            "Press Shift+Insert or Ctrl+V to paste",
        );
        Ok(())
    }
}
