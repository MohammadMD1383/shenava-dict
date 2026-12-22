//! Edge cases for configuration parsing, validation and persistence.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use dictate_core::{AsrMode, Config, DictateError, KeyName, KeyTrigger, PasteShortcut};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "shenava_core_cfg_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn check(edit: impl FnOnce(&mut Config)) -> bool {
    let mut cfg = Config::default();
    edit(&mut cfg);
    cfg.validate().is_ok()
}

#[test]
fn default_path_points_at_app_config_file() {
    let path = Config::default_path().unwrap();
    assert_eq!(path.file_name().unwrap(), "config.toml");
    assert!(path.to_string_lossy().contains("shenava-dict"));
}

#[test]
fn missing_sections_and_fields_fall_back_to_defaults() {
    let empty: Config = toml::from_str("").unwrap();
    assert_eq!(empty, Config::default());

    let partial: Config =
        toml::from_str("[asr]\nmode = \"full\"\n[hotkey]\nkey = \"F9\"\n").unwrap();
    let mut expected = Config::default();
    expected.asr.mode = AsrMode::Full;
    expected.hotkey.key = "F9".to_string();
    assert_eq!(partial, expected);
}

#[test]
fn unknown_keys_are_ignored() {
    let cfg: Config = toml::from_str("future_option = 1\n[asr]\nnew_knob = true\n").unwrap();
    assert_eq!(cfg, Config::default());
}

#[test]
fn numeric_limits_are_inclusive() {
    assert!(check(|c| c.hotkey.release_tail_ms = 0));
    assert!(check(|c| c.hotkey.release_tail_ms = 2000));
    assert!(!check(|c| c.hotkey.release_tail_ms = 2001));

    assert!(!check(|c| c.asr.stream_interval_ms = 39));
    assert!(check(|c| c.asr.stream_interval_ms = 40));
    assert!(check(|c| c.asr.stream_interval_ms = 1000));
    assert!(!check(|c| c.asr.stream_interval_ms = 1001));

    assert!(check(|c| c.asr.beam = 1));
}

#[test]
fn backend_names_are_validated_ignoring_case_and_padding() {
    for name in ["auto", "evdev", "portal", " EvDev "] {
        assert!(
            check(|c| c.hotkey.backend = name.to_string()),
            "hotkey {name:?}"
        );
    }
    for name in [
        "auto",
        "ibus",
        "uinput",
        "portal",
        "wtype",
        "xdotool",
        "clipboard",
        " IBus ",
    ] {
        assert!(
            check(|c| c.injector.backend = name.to_string()),
            "injector {name:?}"
        );
    }
    assert!(!check(|c| c.hotkey.backend = String::new()));
    assert!(!check(|c| c.injector.backend = String::new()));
}

#[test]
fn blank_language_codes_are_rejected() {
    assert!(!check(
        |c| c.asr.languages = vec!["fa".to_string(), "  ".to_string()]
    ));
    assert!(check(|c| c.asr.languages = vec!["fa".to_string()]));
}

#[test]
fn paste_shortcut_spellings() {
    for (spec, expected) in [
        ("shift+insert", PasteShortcut::ShiftInsert),
        ("Shift_Insert", PasteShortcut::ShiftInsert),
        (" CTRL+V ", PasteShortcut::CtrlV),
        ("control v", PasteShortcut::CtrlV),
        ("shift+ctrl+v", PasteShortcut::CtrlShiftV),
        ("Control+Shift+V", PasteShortcut::CtrlShiftV),
    ] {
        assert_eq!(PasteShortcut::parse(spec).unwrap(), expected, "{spec:?}");
    }
    for spec in ["", "ctrl-v", "v", "alt+v"] {
        assert!(PasteShortcut::parse(spec).is_err(), "{spec:?}");
    }
    assert!(!check(|c| c.injector.paste_shortcut = "ctrl-v".to_string()));
}

#[test]
fn key_name_aliases() {
    for (token, expected) in [
        ("control", KeyName::LeftCtrl),
        ("RCtrl", KeyName::RightCtrl),
        ("AltGr", KeyName::RightAlt),
        ("win", KeyName::LeftSuper),
        ("meta", KeyName::LeftSuper),
        ("caps", KeyName::CapsLock),
        ("break", KeyName::Pause),
        ("return", KeyName::Enter),
        ("ESC", KeyName::Escape),
        (" f12 ", KeyName::F12),
        ("q", KeyName::Letter('Q')),
        ("7", KeyName::Digit('7')),
    ] {
        assert_eq!(KeyName::parse(token).unwrap(), expected, "{token:?}");
    }
    for token in ["", "f13", "f0", "é", "-", "ctrl alt"] {
        assert!(KeyName::parse(token).is_err(), "{token:?}");
    }
}

#[test]
fn every_named_key_survives_a_canonical_name_round_trip() {
    let mut keys = vec![
        KeyName::LeftCtrl,
        KeyName::RightCtrl,
        KeyName::LeftShift,
        KeyName::RightShift,
        KeyName::LeftAlt,
        KeyName::RightAlt,
        KeyName::LeftSuper,
        KeyName::RightSuper,
        KeyName::CapsLock,
        KeyName::ScrollLock,
        KeyName::Pause,
        KeyName::Insert,
        KeyName::Space,
        KeyName::Enter,
        KeyName::Tab,
        KeyName::Escape,
        KeyName::F1,
        KeyName::F2,
        KeyName::F3,
        KeyName::F4,
        KeyName::F5,
        KeyName::F6,
        KeyName::F7,
        KeyName::F8,
        KeyName::F9,
        KeyName::F10,
        KeyName::F11,
        KeyName::F12,
    ];
    keys.extend(('A'..='Z').map(KeyName::Letter));
    keys.extend(('0'..='9').map(KeyName::Digit));
    for key in keys {
        assert_eq!(KeyName::parse(&key.canonical_name()).unwrap(), key);
    }
}

#[test]
fn trigger_separator_edge_cases() {
    for spec in ["", "+", " + "] {
        assert!(KeyTrigger::parse(spec).is_err(), "{spec:?}");
    }
    let padded = KeyTrigger::parse(" ctrl ++ d ").unwrap();
    assert_eq!(padded.to_config_string(), "Ctrl+D");
    assert_eq!(
        padded.all_keys(),
        vec![KeyName::LeftCtrl, KeyName::Letter('D')]
    );
    assert!(KeyTrigger::parse("Ctrl+bogus").is_err());
}

#[test]
fn bare_modifier_means_a_lone_modifier_key() {
    for spec in ["Ctrl", "RightShift", "RightAlt", "Super"] {
        assert!(
            KeyTrigger::parse(spec).unwrap().is_bare_modifier(),
            "{spec}"
        );
    }
    for spec in ["F9", "CapsLock", "Space", "Ctrl+Alt"] {
        assert!(
            !KeyTrigger::parse(spec).unwrap().is_bare_modifier(),
            "{spec}"
        );
    }
}

#[test]
fn load_or_create_writes_a_new_file_then_reads_it_back() {
    let tmp = TempDir::new();
    let path = tmp.0.join("nested").join("deeper").join("config.toml");

    let created = Config::load_or_create(&path).unwrap();
    let written = fs::read_to_string(&path).unwrap();

    // A machine-wide config, when installed, seeds new user configs.
    let system = Path::new("/etc/shenava-dict/config.toml");
    if system.exists() {
        assert_eq!(written, fs::read_to_string(system).unwrap());
    } else {
        assert_eq!(written, Config::default_toml_documented());
        assert_eq!(created, Config::default());
    }
    assert_eq!(Config::load_or_create(&path).unwrap(), created);
}

#[test]
fn load_reports_bad_files_and_leaves_them_untouched() {
    let tmp = TempDir::new();
    let path = tmp.0.join("config.toml");
    for body in [
        "this is = = not toml",
        "[asr]\nbeam = \"four\"\n",
        "[asr]\nmode = \"Streaming\"\n",
        "[hotkey]\nmin_hold_ms = -1\n",
        "[asr]\nbeam = 0\n",
    ] {
        fs::write(&path, body).unwrap();
        let err = Config::load_or_create(&path).unwrap_err();
        assert!(
            matches!(err, DictateError::Config(_)),
            "{body:?} gave {err}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
    }
}

#[test]
fn documented_toml_of_defaults_parses_back() {
    let text = Config::default().to_toml_documented().unwrap();
    let parsed: Config = toml::from_str(&text).unwrap();
    assert_eq!(parsed, Config::default());
}

#[test]
fn save_round_trips_awkward_strings() {
    let tmp = TempDir::new();
    let path = tmp.0.join("config.toml");
    let mut cfg = Config::default();
    cfg.audio.device = "میکروفون\n# not a comment\t'quoted'".to_string();
    cfg.asr.model = "/models/with space/#1/model.tzf".to_string();
    cfg.save(&path).unwrap();
    assert_eq!(Config::load_or_create(&path).unwrap(), cfg);
}

#[test]
fn save_replaces_the_file_without_leaving_temporaries() {
    let tmp = TempDir::new();
    let path = tmp.0.join("config.toml");
    fs::write(&path, "stale").unwrap();
    Config::default().save(&path).unwrap();
    assert_eq!(entries(&tmp.0), vec!["config.toml"]);
    assert_eq!(Config::load_or_create(&path).unwrap(), Config::default());
}

#[test]
fn save_rejects_invalid_config_without_clobbering() {
    let tmp = TempDir::new();
    let path = tmp.0.join("config.toml");
    fs::write(&path, "original").unwrap();
    let mut cfg = Config::default();
    cfg.asr.beam = 0;
    assert!(cfg.save(&path).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
}

#[test]
fn failed_rename_removes_the_temporary_file() {
    let tmp = TempDir::new();
    let target = tmp.0.join("config.toml");
    // A directory in the way makes the final rename fail on every OS.
    fs::create_dir(&target).unwrap();
    let err = Config::default().save(&target).unwrap_err();
    assert!(matches!(err, DictateError::Io(_)), "{err}");
    assert_eq!(entries(&tmp.0), vec!["config.toml"]);
}
