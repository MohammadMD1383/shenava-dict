use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::error::{DictateError, Result};
use crate::model_manager::find_preset;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: HotkeyConfig,
    pub asr: AsrConfig,
    pub audio: AudioConfig,
    pub injector: InjectorConfig,
    pub notifications: NotificationConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// "auto", "evdev", or "portal"
    pub backend: String,
    /// Key or combo to press-and-hold, e.g. "F9", "RightAlt", "Super+Space", "Ctrl+Alt+D"
    pub key: String,
    /// Minimum hold duration (ms) to avoid accidental taps
    pub min_hold_ms: u64,
    /// Extra audio capture after key release (ms) to drain audio buffer and catch trailing syllables
    pub release_tail_ms: u64,
    /// Maximum single recording duration in seconds (0 = unlimited)
    pub max_duration_secs: u64,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            backend: "auto".to_string(),
            key: "RightAlt".to_string(),
            min_hold_ms: 200,
            release_tail_ms: 280,
            max_duration_secs: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AsrMode {
    Full,
    Streaming,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AsrConfig {
    /// Model preset name (e.g. "shenava-rizeh") or path to a .tzf / .tzf.gz file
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
            model: "shenava-rizeh".to_string(),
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
                    DictateError::Config(format!(
                        "invalid system config at {}: {e}",
                        sys_cfg.display()
                    ))
                })?;
                cfg.validate()?;
                fs::write(path, raw)?;
                return Ok(cfg);
            }
            fs::write(path, Self::default_toml_documented())?;
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        let mut cfg: Config = toml::from_str(&raw).map_err(|e| {
            DictateError::Config(format!("invalid config at {}: {e}", path.display()))
        })?;
        cfg.validate()?;
        cfg.follow_latest_model();
        Ok(cfg)
    }

    /// Old defaults named one release ("shenava-rizeh-v1.5") but now load the latest,
    /// so show the name that says so. The file is rewritten only on the next save.
    fn follow_latest_model(&mut self) {
        if let Some(preset) = find_preset(&self.asr.model) {
            self.asr.model = preset.name.to_string();
        }
    }

    pub fn validate(&self) -> Result<()> {
        let hk_backend = self.hotkey.backend.trim().to_ascii_lowercase();
        if !matches!(hk_backend.as_str(), "auto" | "evdev" | "portal") {
            return Err(DictateError::Config(format!(
                "unknown hotkey.backend '{}' (expected auto, evdev, or portal)",
                self.hotkey.backend
            )));
        }
        KeyTrigger::parse(&self.hotkey.key)?;
        if self.hotkey.release_tail_ms > 2000 {
            return Err(DictateError::Config(
                "hotkey.release_tail_ms must be <= 2000".to_string(),
            ));
        }

        if self.asr.languages.is_empty() || self.asr.languages.iter().any(|l| l.trim().is_empty()) {
            return Err(DictateError::Config(
                "asr.languages must contain at least one non-empty language code".to_string(),
            ));
        }
        if self.asr.beam == 0 {
            return Err(DictateError::Config("asr.beam must be >= 1".to_string()));
        }
        if !(40..=1000).contains(&self.asr.stream_interval_ms) {
            return Err(DictateError::Config(
                "asr.stream_interval_ms must be between 40 and 1000".to_string(),
            ));
        }

        let inj_backend = self.injector.backend.trim().to_ascii_lowercase();
        if !matches!(
            inj_backend.as_str(),
            "auto" | "ibus" | "uinput" | "portal" | "wtype" | "xdotool" | "clipboard"
        ) {
            return Err(DictateError::Config(format!(
                "unknown injector.backend '{}'",
                self.injector.backend
            )));
        }
        PasteShortcut::parse(&self.injector.paste_shortcut)?;
        Ok(())
    }

    pub fn to_toml_documented(&self) -> Result<String> {
        let toml_str = |s: &str| toml::Value::String(s.to_string()).to_string();
        let mode_str = match self.asr.mode {
            AsrMode::Streaming => "streaming",
            AsrMode::Full => "full",
        };
        let langs_array = self
            .asr
            .languages
            .iter()
            .map(|l| toml_str(l))
            .collect::<Vec<_>>()
            .join(", ");

        Ok(format!(
            "# shenava-dict configuration\n\n\
             [hotkey]\n\
             # \"auto\", \"evdev\" (requires input group), or \"portal\" (GNOME/KDE Wayland GlobalShortcuts)\n\
             backend = {}\n\
             # Key or combo to press-and-hold: \"RightAlt\", \"F9\", \"RightCtrl\", \"Pause\", \"Super+Space\", \"Ctrl+Alt+D\"\n\
             key = {}\n\
             # Ignore taps shorter than this (ms)\n\
             min_hold_ms = {}\n\
             # Keep recording briefly after key release (ms) to capture trailing syllables & audio latency\n\
             release_tail_ms = {}\n\
             # Safety cap on a single recording in seconds (0 = unlimited)\n\
             max_duration_secs = {}\n\n\
             [asr]\n\
             # Model preset (\"shenava-rizeh\") or path to a .tzf / .tzf.gz file\n\
             model = {}\n\
             # Allowed languages in priority order\n\
             languages = [{}]\n\
             # \"streaming\" (live typing + autocorrect while holding) or \"full\" (transcribe on release)\n\
             mode = {}\n\
             # Interval (ms) between live streaming audio chunks\n\
             stream_interval_ms = {}\n\
             # Beam width for full-context pass (1 = greedy, 4 = default)\n\
             beam = {}\n\
             # Worker threads (0 = auto)\n\
             threads = {}\n\
             # Unload model from RAM after N seconds idle (0 = keep loaded)\n\
             idle_unload_secs = {}\n\
             # Append a trailing space after each dictated utterance\n\
             append_space = {}\n\n\
             [audio]\n\
             # Substring of input device name, or \"\" for system default\n\
             device = {}\n\n\
             [injector]\n\
             # \"auto\" (prefers IBus direct typing, then uinput/portal fallback), \"ibus\", \"uinput\", \"portal\", \"wtype\", \"xdotool\", or \"clipboard\"\n\
             backend = {}\n\
             # \"shift+insert\" works in Kitty/terminals AND GNOME/Qt/browsers\n\
             paste_shortcut = {}\n\
             restore_clipboard = {}\n\
             paste_delay_ms = {}\n\
             restore_delay_ms = {}\n\n\
             [notifications]\n\
             enabled = {}\n\
             show_recording_status = {}\n",
            toml_str(&self.hotkey.backend),
            toml_str(&self.hotkey.key),
            self.hotkey.min_hold_ms,
            self.hotkey.release_tail_ms,
            self.hotkey.max_duration_secs,
            toml_str(&self.asr.model),
            langs_array,
            toml_str(mode_str),
            self.asr.stream_interval_ms,
            self.asr.beam,
            self.asr.threads,
            self.asr.idle_unload_secs,
            self.asr.append_space,
            toml_str(&self.audio.device),
            toml_str(&self.injector.backend),
            toml_str(&self.injector.paste_shortcut),
            self.injector.restore_clipboard,
            self.injector.paste_delay_ms,
            self.injector.restore_delay_ms,
            self.notifications.enabled,
            self.notifications.show_recording_status,
        ))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = self.to_toml_documented()?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml");
        let tmp_name = format!(".{file_name}.tmp.{}", std::process::id());
        let tmp_path = path.with_file_name(tmp_name);
        fs::write(&tmp_path, content)?;
        if let Err(e) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(e.into());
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
# Keep recording briefly after key release (ms) to capture trailing syllables & audio latency
release_tail_ms = 280
# Safety cap on a single recording in seconds (0 = unlimited)
max_duration_secs = 0

[asr]
# Model preset ("shenava-rizeh") or path to a .tzf / .tzf.gz file
model = "shenava-rizeh"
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

    pub fn canonical_name(&self) -> String {
        match self {
            Self::LeftCtrl => "Ctrl".to_string(),
            Self::RightCtrl => "RightCtrl".to_string(),
            Self::LeftShift => "Shift".to_string(),
            Self::RightShift => "RightShift".to_string(),
            Self::LeftAlt => "Alt".to_string(),
            Self::RightAlt => "RightAlt".to_string(),
            Self::LeftSuper => "Super".to_string(),
            Self::RightSuper => "RightSuper".to_string(),
            Self::CapsLock => "CapsLock".to_string(),
            Self::ScrollLock => "ScrollLock".to_string(),
            Self::Pause => "Pause".to_string(),
            Self::Insert => "Insert".to_string(),
            Self::Space => "Space".to_string(),
            Self::Enter => "Enter".to_string(),
            Self::Tab => "Tab".to_string(),
            Self::Escape => "Escape".to_string(),
            Self::F1 => "F1".to_string(),
            Self::F2 => "F2".to_string(),
            Self::F3 => "F3".to_string(),
            Self::F4 => "F4".to_string(),
            Self::F5 => "F5".to_string(),
            Self::F6 => "F6".to_string(),
            Self::F7 => "F7".to_string(),
            Self::F8 => "F8".to_string(),
            Self::F9 => "F9".to_string(),
            Self::F10 => "F10".to_string(),
            Self::F11 => "F11".to_string(),
            Self::F12 => "F12".to_string(),
            Self::Letter(c) => c.to_ascii_uppercase().to_string(),
            Self::Digit(d) => d.to_string(),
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
            return Err(DictateError::Config(
                "hotkey.key cannot be empty".to_string(),
            ));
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

    pub fn to_config_string(&self) -> String {
        let mut parts: Vec<String> = self.modifiers.iter().map(KeyName::canonical_name).collect();
        parts.push(self.key.canonical_name());
        parts.join("+")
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
        assert_eq!(cfg.hotkey.release_tail_ms, 280);
        assert_eq!(cfg.hotkey.max_duration_secs, 0);
        assert_eq!(cfg.asr.model, "shenava-rizeh");
        assert_eq!(cfg.asr.languages, vec!["fa", "en"]);
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn key_trigger_round_trip() {
        for spec in ["RightAlt", "RightCtrl", "F9", "Ctrl+Alt+D", "Super+Space"] {
            let parsed = KeyTrigger::parse(spec).unwrap();
            let s = parsed.to_config_string();
            assert_eq!(s, spec);
            assert_eq!(KeyTrigger::parse(&s).unwrap(), parsed);
        }
    }

    #[test]
    fn config_save_and_reload_round_trip() {
        let dir = std::env::temp_dir().join(format!("shenava_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");

        let mut cfg = Config::default();
        cfg.hotkey.backend = "evdev".to_string();
        cfg.hotkey.key = "Super+Space".to_string();
        cfg.hotkey.min_hold_ms = 120;
        cfg.hotkey.release_tail_ms = 350;
        cfg.hotkey.max_duration_secs = 90;
        cfg.asr.model = r#"C:\models\"custom"\model.tzf"#.to_string();
        cfg.asr.languages = vec!["en".to_string(), "fa".to_string()];
        cfg.asr.mode = AsrMode::Full;
        cfg.asr.stream_interval_ms = 200;
        cfg.asr.beam = 6;
        cfg.asr.threads = 4;
        cfg.asr.idle_unload_secs = 0;
        cfg.asr.append_space = true;
        cfg.audio.device = "USB \"Studio\" Mic".to_string();
        cfg.injector.backend = "ibus".to_string();
        cfg.injector.paste_shortcut = "ctrl+shift+v".to_string();
        cfg.injector.restore_clipboard = false;
        cfg.injector.paste_delay_ms = 45;
        cfg.injector.restore_delay_ms = 300;
        cfg.notifications.enabled = false;
        cfg.notifications.show_recording_status = true;

        cfg.save(&path).unwrap();
        let reloaded = Config::load_or_create(&path).unwrap();
        assert_eq!(reloaded, cfg);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_validate_rejects_invalid_values() {
        let mut cfg = Config::default();
        cfg.asr.languages.clear();
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.hotkey.backend = "bogus".to_string();
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.hotkey.release_tail_ms = 5000;
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.injector.backend = "bogus".to_string();
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.asr.beam = 0;
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.asr.stream_interval_ms = 20;
        assert!(cfg.validate().is_err());

        let mut cfg = Config::default();
        cfg.hotkey.key = "NotARealKey".to_string();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn loading_renames_a_versioned_preset() {
        let path = std::env::temp_dir().join(format!("shenava_rename_{}.toml", std::process::id()));
        fs::write(&path, "[asr]\nmodel = \"shenava-rizeh-v1.5\"\n").unwrap();
        let cfg = Config::load_or_create(&path);
        let _ = fs::remove_file(&path);
        assert_eq!(cfg.unwrap().asr.model, "shenava-rizeh");
    }
}
