use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::error::{DictateError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: HotkeyConfig,
    pub asr: AsrConfig,
    pub audio: AudioConfig,
    pub injector: InjectorConfig,
    pub notifications: NotificationConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: HotkeyConfig::default(),
            asr: AsrConfig::default(),
            audio: AudioConfig::default(),
            injector: InjectorConfig::default(),
            notifications: NotificationConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// "auto", "evdev", or "portal"
    pub backend: String,
    /// Key or combo to press-and-hold, e.g. "F9", "RightAlt", "Super+Space", "Ctrl+Alt+D"
    pub key: String,
    /// Minimum hold duration (ms) to avoid accidental taps
    pub min_hold_ms: u64,
    /// Maximum single recording duration (seconds)
    pub max_duration_secs: u64,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            backend: "auto".to_string(),
            key: "RightAlt".to_string(),
            min_hold_ms: 200,
            max_duration_secs: 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AsrMode {
    Full,
    Streaming,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AsrConfig {
    /// Model preset name (e.g. "shenava-rizeh-v1.5") or path to a .tzf / .tzf.gz file
    pub model: String,
    /// Allowed languages, e.g. ["fa", "en"] or ["fa"]
    pub languages: Vec<String>,
    /// "full" or "streaming" (live typing with autocorrect)
    pub mode: AsrMode,
    /// Interval (ms) between live streaming audio chunks
    pub stream_interval_ms: u64,
    /// Beam width for full-context pass (1 = greedy, 4 = default)
    pub beam: usize,
    /// Worker threads for tinyasr (0 = auto-detect up to 2)
    pub threads: usize,
    /// Unload model from RAM after N seconds of inactivity (0 = never unload)
    pub idle_unload_secs: u64,
    /// Append a trailing space after each injected utterance
    pub append_space: bool,
}

impl Default for AsrConfig {
    fn default() -> Self {
        Self {
            model: "shenava-rizeh-v1.5".to_string(),
            languages: vec!["fa".to_string(), "en".to_string()],
            mode: AsrMode::Streaming,
            stream_interval_ms: 160,
            beam: 4,
            threads: 2,
            idle_unload_secs: 300,
            append_space: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Substring of input device name, or "" for system default
    pub device: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasteShortcut {
    ShiftInsert,
    CtrlV,
    CtrlShiftV,
}

impl PasteShortcut {
    pub fn parse(s: &str) -> Result<Self> {
        let norm = s.trim().to_ascii_lowercase().replace(['_', ' '], "+");
        match norm.as_str() {
            "shift+insert" => Ok(Self::ShiftInsert),
            "ctrl+v" | "control+v" => Ok(Self::CtrlV),
            "ctrl+shift+v" | "shift+ctrl+v" | "control+shift+v" => Ok(Self::CtrlShiftV),
            _ => Err(DictateError::Config(format!(
                "unknown paste_shortcut '{s}', expected 'shift+insert', 'ctrl+v', or 'ctrl+shift+v'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InjectorConfig {
    /// "auto", "ibus", "uinput", "portal", "wtype", "xdotool", or "clipboard"
    pub backend: String,
    /// Paste keystroke used by uinput/portal/xdotool ("shift+insert", "ctrl+v", "ctrl+shift+v")
    pub paste_shortcut: String,
    /// Restore previous clipboard/primary contents after pasting
    pub restore_clipboard: bool,
    /// Delay (ms) after setting clipboard before sending paste keystroke
    pub paste_delay_ms: u64,
    /// Delay (ms) after pasting before restoring previous clipboard contents
    pub restore_delay_ms: u64,
}

impl Default for InjectorConfig {
    fn default() -> Self {
        Self {
            backend: "auto".to_string(),
            paste_shortcut: "shift+insert".to_string(),
            restore_clipboard: true,
            paste_delay_ms: 30,
            restore_delay_ms: 250,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationConfig {
    pub enabled: bool,
    pub show_recording_status: bool,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_recording_status: false,
        }
    }
}

impl Config {
    pub fn default_path() -> Result<PathBuf> {
        if let Some(dirs) = ProjectDirs::from("io.github", "shenava-dict", "shenava-dict") {
            return Ok(dirs.config_dir().join("config.toml"));
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("shenava-dict").join("config.toml"));
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            return Ok(PathBuf::from(home)
                .join(".config")
                .join("shenava-dict")
                .join("config.toml"));
        }
        Err(DictateError::Config(
            "could not determine configuration directory".to_string(),
        ))
    }

    pub fn load_or_create(path: &Path) -> Result<Self> {
        if !path.exists() {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let sys_cfg = Path::new("/etc/shenava-dict/config.toml");
            if sys_cfg.exists() && path != sys_cfg {
                let raw = fs::read_to_string(sys_cfg)?;
                let cfg: Config = toml::from_str(&raw).map_err(|e| {
                    DictateError::Config(format!("invalid system config at {}: {e}", sys_cfg.display()))
                })?;
                cfg.validate()?;
                fs::write(path, raw)?;
                return Ok(cfg);
            }
            fs::write(path, Self::default_toml_documented())?;
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        let cfg: Config = toml::from_str(&raw)
            .map_err(|e| DictateError::Config(format!("invalid config at {}: {e}", path.display())))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        KeyTrigger::parse(&self.hotkey.key)?;
        PasteShortcut::parse(&self.injector.paste_shortcut)?;
        if self.asr.beam == 0 {
            return Err(DictateError::Config("asr.beam must be >= 1".to_string()));
        }
        Ok(())
    }

    pub fn parsed_hotkey(&self) -> Result<KeyTrigger> {
        KeyTrigger::parse(&self.hotkey.key)
    }

    pub fn parsed_paste_shortcut(&self) -> Result<PasteShortcut> {
        PasteShortcut::parse(&self.injector.paste_shortcut)
    }

    pub fn default_toml_documented() -> &'static str {
        r#"# shenava-dict configuration

[hotkey]
# "auto", "evdev" (requires input group), or "portal" (GNOME/KDE Wayland GlobalShortcuts)
backend = "auto"
# Key or combo to press-and-hold: "RightAlt", "F9", "RightCtrl", "Pause", "Super+Space", "Ctrl+Alt+D"
key = "RightAlt"
# Ignore taps shorter than this (ms)
min_hold_ms = 200
# Safety cap on a single recording (seconds)
max_duration_secs = 60

[asr]
# Model preset ("shenava-rizeh-v1.5") or path to a .tzf / .tzf.gz file
model = "shenava-rizeh-v1.5"
# Allowed languages in priority order
languages = ["fa", "en"]
# "streaming" (live typing + autocorrect while holding) or "full" (transcribe on release)
mode = "streaming"
# Interval (ms) between live streaming audio chunks
stream_interval_ms = 160
# Beam width for full-context pass (1 = greedy, 4 = default)
beam = 4
# Worker threads (0 = auto)
threads = 2
# Unload model from RAM after N seconds idle (0 = keep loaded)
idle_unload_secs = 300
# Append a trailing space after each dictated utterance
append_space = false

[audio]
# Substring of input device name, or "" for system default
device = ""

[injector]
# "auto" (prefers IBus direct typing, then uinput/portal fallback), "ibus", "uinput", "portal", "wtype", "xdotool", or "clipboard"
backend = "auto"
# "shift+insert" works in Kitty/terminals AND GNOME/Qt/browsers
paste_shortcut = "shift+insert"
restore_clipboard = true
paste_delay_ms = 30
restore_delay_ms = 250

[notifications]
enabled = true
show_recording_status = false
"#
    }
}

/// Platform-agnostic key names for press-and-hold triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyName {
    LeftCtrl,
    RightCtrl,
    LeftShift,
    RightShift,
    LeftAlt,
    RightAlt,
    LeftSuper,
    RightSuper,
    CapsLock,
    ScrollLock,
    Pause,
    Insert,
    Space,
    Enter,
    Tab,
    Escape,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Letter(char), // 'A'..='Z'
    Digit(char),  // '0'..='9'
}

impl KeyName {
    pub fn parse(token: &str) -> Result<Self> {
        let t = token.trim();
        if t.len() == 1 {
            let ch = t.chars().next().unwrap();
            if ch.is_ascii_alphabetic() {
                return Ok(Self::Letter(ch.to_ascii_uppercase()));
            }
            if ch.is_ascii_digit() {
                return Ok(Self::Digit(ch));
            }
        }
        match t.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "leftctrl" | "lctrl" => Ok(Self::LeftCtrl),
            "rightctrl" | "rctrl" => Ok(Self::RightCtrl),
            "shift" | "leftshift" | "lshift" => Ok(Self::LeftShift),
            "rightshift" | "rshift" => Ok(Self::RightShift),
            "alt" | "leftalt" | "lalt" => Ok(Self::LeftAlt),
            "rightalt" | "ralt" | "altgr" => Ok(Self::RightAlt),
            "super" | "meta" | "logo" | "win" | "leftsuper" | "lsuper" => Ok(Self::LeftSuper),
            "rightsuper" | "rsuper" => Ok(Self::RightSuper),
            "capslock" | "caps" => Ok(Self::CapsLock),
            "scrolllock" => Ok(Self::ScrollLock),
            "pause" | "break" => Ok(Self::Pause),
            "insert" => Ok(Self::Insert),
            "space" => Ok(Self::Space),
            "enter" | "return" => Ok(Self::Enter),
            "tab" => Ok(Self::Tab),
            "esc" | "escape" => Ok(Self::Escape),
            "f1" => Ok(Self::F1),
            "f2" => Ok(Self::F2),
            "f3" => Ok(Self::F3),
            "f4" => Ok(Self::F4),
            "f5" => Ok(Self::F5),
            "f6" => Ok(Self::F6),
            "f7" => Ok(Self::F7),
            "f8" => Ok(Self::F8),
            "f9" => Ok(Self::F9),
            "f10" => Ok(Self::F10),
            "f11" => Ok(Self::F11),
            "f12" => Ok(Self::F12),
            _ => Err(DictateError::Config(format!("unknown key name '{token}'"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyTrigger {
    pub modifiers: Vec<KeyName>,
    pub key: KeyName,
}

impl KeyTrigger {
    pub fn parse(spec: &str) -> Result<Self> {
        let parts: Vec<&str> = spec
            .split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            return Err(DictateError::Config("hotkey.key cannot be empty".to_string()));
        }
        let mut parsed: Vec<KeyName> = parts
            .into_iter()
            .map(KeyName::parse)
            .collect::<Result<Vec<_>>>()?;
        let key = parsed.pop().unwrap();
        Ok(Self {
            modifiers: parsed,
            key,
        })
    }

    pub fn all_keys(&self) -> Vec<KeyName> {
        let mut v = self.modifiers.clone();
        v.push(self.key);
        v
    }

    pub fn is_bare_modifier(&self) -> bool {
        self.modifiers.is_empty()
            && matches!(
                self.key,
                KeyName::LeftCtrl
                    | KeyName::RightCtrl
                    | KeyName::LeftShift
                    | KeyName::RightShift
                    | KeyName::LeftAlt
                    | KeyName::RightAlt
                    | KeyName::LeftSuper
                    | KeyName::RightSuper
            )
    }
}

impl fmt::Display for KeyTrigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for m in &self.modifiers {
            write!(f, "{m:?}+")?;
        }
        write!(f, "{:?}", self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_and_combo_triggers() {
        let f9 = KeyTrigger::parse("F9").unwrap();
        assert!(f9.modifiers.is_empty());
        assert_eq!(f9.key, KeyName::F9);

        let ralt = KeyTrigger::parse("RightAlt").unwrap();
        assert!(ralt.modifiers.is_empty());
        assert_eq!(ralt.key, KeyName::RightAlt);

        let combo = KeyTrigger::parse("Ctrl+Alt+d").unwrap();
        assert_eq!(combo.modifiers, vec![KeyName::LeftCtrl, KeyName::LeftAlt]);
        assert_eq!(combo.key, KeyName::Letter('D'));

        let super_space = KeyTrigger::parse("Super+Space").unwrap();
        assert_eq!(super_space.modifiers, vec![KeyName::LeftSuper]);
        assert_eq!(super_space.key, KeyName::Space);
    }

    #[test]
    fn parses_documented_default_toml() {
        let cfg: Config = toml::from_str(Config::default_toml_documented()).unwrap();
        cfg.validate().unwrap();
        assert_eq!(cfg.hotkey.key, "RightAlt");
        assert_eq!(cfg.asr.model, "shenava-rizeh-v1.5");
        assert_eq!(cfg.asr.languages, vec!["fa", "en"]);
    }
}
