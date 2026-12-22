//! Smoke tests for the `shenava-dict` binary. Only commands that need no
//! microphone, display, D-Bus or network are run.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "shenava_cli_{}_{}",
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

/// Runs the binary with every home-like variable redirected into `home`.
fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_shenava-dict"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env_remove("RUST_LOG")
        .output()
        .expect("failed to run shenava-dict")
}

fn stdout_of(out: &Output) -> String {
    assert!(
        out.status.success(),
        "exit {}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn help_lists_the_subcommands() {
    let tmp = TempDir::new();
    let help = stdout_of(&run(&tmp.0, &["--help"]));
    for name in ["daemon", "setup", "doctor", "model", "config", "test-file"] {
        assert!(help.contains(name), "missing {name} in:\n{help}");
    }
}

#[test]
fn version_matches_the_package() {
    let tmp = TempDir::new();
    let version = stdout_of(&run(&tmp.0, &["--version"]));
    assert!(version.contains(env!("CARGO_PKG_VERSION")), "{version}");
}

#[test]
fn unknown_subcommand_fails() {
    let tmp = TempDir::new();
    assert!(!run(&tmp.0, &["frobnicate"]).status.success());
}

#[test]
fn config_init_then_show_prints_the_file() {
    let tmp = TempDir::new();
    let cfg = tmp.0.join("sub").join("config.toml");
    let cfg_arg = cfg.to_str().unwrap();

    let init = stdout_of(&run(&tmp.0, &["--config", cfg_arg, "config", "init"]));
    assert!(init.contains(cfg_arg), "{init}");
    let written = fs::read_to_string(&cfg).unwrap();
    assert!(!written.is_empty());

    let shown = stdout_of(&run(&tmp.0, &["--config", cfg_arg, "config", "show"]));
    assert_eq!(shown, format!("{written}\n"));

    let path = stdout_of(&run(&tmp.0, &["config", "path", "--config", cfg_arg]));
    assert_eq!(path.trim_end(), cfg_arg);
}

#[test]
fn config_init_keeps_an_existing_file() {
    let tmp = TempDir::new();
    let cfg = tmp.0.join("config.toml");
    let body = "# mine\n[hotkey]\nkey = \"F9\"\n";
    fs::write(&cfg, body).unwrap();
    stdout_of(&run(
        &tmp.0,
        &["--config", cfg.to_str().unwrap(), "config", "init"],
    ));
    assert_eq!(fs::read_to_string(&cfg).unwrap(), body);
}

#[test]
fn invalid_config_fails_with_a_message() {
    let tmp = TempDir::new();
    let cfg = tmp.0.join("config.toml");
    fs::write(&cfg, "[asr]\nbeam = 0\n").unwrap();
    let out = run(
        &tmp.0,
        &["--config", cfg.to_str().unwrap(), "config", "show"],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("asr.beam"), "{err}");
}

#[test]
fn model_list_names_every_preset() {
    let tmp = TempDir::new();
    let cfg = tmp.0.join("config.toml");
    let list = stdout_of(&run(
        &tmp.0,
        &["--config", cfg.to_str().unwrap(), "model", "list"],
    ));
    for preset in dictate_core::model_manager::PRESETS {
        assert!(list.contains(preset.name), "{list}");
    }
    assert!(!cfg.exists(), "listing models must not create a config");
}

#[test]
fn downloading_an_unknown_preset_fails_offline() {
    let tmp = TempDir::new();
    let cfg = tmp.0.join("config.toml");
    let dir = tmp.0.join("models");
    let out = run(
        &tmp.0,
        &[
            "--config",
            cfg.to_str().unwrap(),
            "model",
            "download",
            "no-such-model",
            "--dir",
            dir.to_str().unwrap(),
        ],
    );
    assert!(!out.status.success());
    assert!(!dir.exists());
}

// Only Linux derives these locations purely from environment variables.
#[cfg(target_os = "linux")]
#[test]
fn default_locations_follow_xdg_variables() {
    let tmp = TempDir::new();
    let config = stdout_of(&run(&tmp.0, &["config", "path"]));
    assert_eq!(
        Path::new(config.trim_end()),
        tmp.0.join("config/shenava-dict/config.toml")
    );
    let models = stdout_of(&run(&tmp.0, &["model", "path"]));
    assert_eq!(
        Path::new(models.trim_end()),
        tmp.0.join("data/shenava-dict/models")
    );
}
