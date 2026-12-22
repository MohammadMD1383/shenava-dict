use std::fs::OpenOptions;
use std::time::Duration;

use dictate_core::{DictateError, InjectorConfig, PasteShortcut, Result, TextInjector};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};

use crate::linux::clipboard;
use crate::linux::hotkey_evdev::VIRTUAL_KBD_NAME;
use crate::linux::keymap::paste_shortcut_keys;

pub struct UinputInjector {
    device: VirtualDevice,
    shortcut: PasteShortcut,
    restore_clipboard: bool,
    paste_delay: Duration,
    restore_delay: Duration,
}

impl UinputInjector {
    pub fn is_available() -> bool {
        OpenOptions::new().write(true).open("/dev/uinput").is_ok()
    }

    pub fn new(config: &InjectorConfig) -> Result<Self> {
        let shortcut = PasteShortcut::parse(&config.paste_shortcut)?;
        let mut keys = AttributeSet::<KeyCode>::new();
        keys.insert(KeyCode::KEY_LEFTSHIFT);
        keys.insert(KeyCode::KEY_LEFTCTRL);
        keys.insert(KeyCode::KEY_INSERT);
        keys.insert(KeyCode::KEY_V);
        keys.insert(KeyCode::KEY_BACKSPACE);

        let device = VirtualDevice::builder()
            .map_err(|e| DictateError::Injector(format!("failed to open /dev/uinput: {e}")))?
            .name(VIRTUAL_KBD_NAME)
            .with_keys(&keys)
            .map_err(|e| DictateError::Injector(format!("uinput with_keys failed: {e}")))?
            .build()
            .map_err(|e| DictateError::Injector(format!("uinput build failed: {e}")))?;

        // Give udev/libinput/Mutter time to register the virtual keyboard once at startup
        std::thread::sleep(Duration::from_millis(120));

        Ok(Self {
            device,
            shortcut,
            restore_clipboard: config.restore_clipboard,
            paste_delay: Duration::from_millis(config.paste_delay_ms),
            restore_delay: Duration::from_millis(config.restore_delay_ms),
        })
    }

    fn emit_paste(&mut self) -> Result<()> {
        let (mods, key) = paste_shortcut_keys(self.shortcut);
        let pause = Duration::from_millis(5);
        if !mods.is_empty() {
            let press_mods: Vec<InputEvent> = mods
                .iter()
                .map(|&m| InputEvent::new(EventType::KEY.0, m.code(), 1))
                .collect();
            self.device
                .emit(&press_mods)
                .map_err(|e| DictateError::Injector(format!("uinput emit failed: {e}")))?;
            std::thread::sleep(pause);
        }
        self.device
            .emit(&[InputEvent::new(EventType::KEY.0, key.code(), 1)])
            .map_err(|e| DictateError::Injector(format!("uinput emit failed: {e}")))?;
        std::thread::sleep(pause);
        self.device
            .emit(&[InputEvent::new(EventType::KEY.0, key.code(), 0)])
            .map_err(|e| DictateError::Injector(format!("uinput emit failed: {e}")))?;
        if !mods.is_empty() {
            std::thread::sleep(pause);
            let release_mods: Vec<InputEvent> = mods
                .iter()
                .rev()
                .map(|&m| InputEvent::new(EventType::KEY.0, m.code(), 0))
                .collect();
            self.device
                .emit(&release_mods)
                .map_err(|e| DictateError::Injector(format!("uinput emit failed: {e}")))?;
        }
        Ok(())
    }
}

impl TextInjector for UinputInjector {
    fn backend_name(&self) -> &'static str {
        "uinput"
    }

    fn delete_chars(&mut self, count: usize) -> Result<()> {
        let pause = Duration::from_millis(3);
        for _ in 0..count {
            self.device
                .emit(&[InputEvent::new(
                    EventType::KEY.0,
                    KeyCode::KEY_BACKSPACE.code(),
                    1,
                )])
                .map_err(|e| DictateError::Injector(format!("uinput backspace failed: {e}")))?;
            std::thread::sleep(pause);
            self.device
                .emit(&[InputEvent::new(
                    EventType::KEY.0,
                    KeyCode::KEY_BACKSPACE.code(),
                    0,
                )])
                .map_err(|e| DictateError::Injector(format!("uinput backspace failed: {e}")))?;
            std::thread::sleep(pause);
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
        self.emit_paste()?;

        if let Some(snap) = snapshot {
            clipboard::schedule_restore(snap, generation, self.restore_delay);
        }
        Ok(())
    }
}
