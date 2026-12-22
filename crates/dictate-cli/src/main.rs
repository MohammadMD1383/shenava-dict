use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use dictate_audio::CpalAudioCapture;
use dictate_audio::resample::read_wav_16k_mono;
use dictate_core::model_manager::{
    PRESETS, download_preset, download_preset_to, models_dir, resolve_model_paths,
};
use dictate_core::{AsrEngine, AudioCapture, Config, DictationController, TinyAsrEngine};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "shenava-dict",
    version,
    about = "Lightweight offline Persian/English press-and-hold dictation service"
)]
struct Cli {
    /// Override path to config.toml
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run the background dictation daemon
    Daemon,
    /// Initialize config, download model, register desktop entry, and optionally install systemd service
    Setup {
        #[arg(long, default_value = "shenava-rizeh-v1.5")]
        model: String,
        #[arg(long)]
        install_service: bool,
    },
    /// Check system capabilities, audio devices, portals, and model status
    Doctor,
    /// Manage ASR models
    Model {
        #[command(subcommand)]
        action: ModelAction,
    },
    /// Manage configuration
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Open the graphical configuration tool
    Gui,
    /// Transcribe a WAV file using the configured tinyasr model
    TestFile {
        path: PathBuf,
        #[arg(long)]
        lang: Vec<String>,
    },
    /// Record from the microphone for N seconds and transcribe
    TestMic {
        #[arg(long, default_value_t = 5)]
        seconds: u64,
        #[arg(long)]
        lang: Vec<String>,
    },
    /// Wait briefly, then inject text into the currently focused window
    TestInject {
        text: String,
        #[arg(long, default_value_t = 2000)]
        delay_ms: u64,
    },
}

#[derive(Subcommand)]
enum ModelAction {
    List,
    Download {
        #[arg(default_value = "shenava-rizeh-v1.5")]
        preset: String,
        /// Target directory for downloaded models (defaults to user data dir)
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    Path,
}

#[derive(Subcommand)]
enum ConfigAction {
    Path,
    Init,
    Show,
}

fn main() -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let cli = Cli::parse();
    let explicit_cfg = cli.config.clone();
    let cfg_path = match cli.config {
        Some(p) => p,
        None => Config::default_path()?,
    };

    match cli.command {
        Commands::Daemon => cmd_daemon(&cfg_path),
        Commands::Setup {
            model,
            install_service,
        } => cmd_setup(&cfg_path, &model, install_service),
        Commands::Doctor => cmd_doctor(&cfg_path),
        Commands::Model { action } => cmd_model(action),
        Commands::Config { action } => cmd_config(&cfg_path, action),
        Commands::Gui => cmd_gui(explicit_cfg.as_ref()),
        Commands::TestFile { path, lang } => cmd_test_file(&cfg_path, &path, lang),
        Commands::TestMic { seconds, lang } => cmd_test_mic(&cfg_path, seconds, lang),
        Commands::TestInject { text, delay_ms } => cmd_test_inject(&cfg_path, &text, delay_ms),
    }
}

fn cmd_daemon(cfg_path: &PathBuf) -> Result<()> {
    let config = Config::load_or_create(cfg_path)?;
    let paths = resolve_model_paths(&config.asr.model)?;

    let asr = Arc::new(TinyAsrEngine::new(
        paths.asr,
        paths.vad,
        config.asr.threads,
        config.asr.mode,
    ));
    let audio = Box::new(CpalAudioCapture::new(config.audio.device.clone())?);
    let audio_info = audio.device_info()?;
    let hotkey = dictate_platform::create_hotkey_listener(&config)?;
    let injector = dictate_platform::create_text_injector(&config)?;
    let notifier = dictate_platform::create_notifier(&config);

    tracing::info!(
        hotkey_backend = hotkey.backend_name(),
        hotkey = %config.hotkey.key,
        injector_backend = injector.backend_name(),
        audio_device = %audio_info.name,
        model = %config.asr.model,
        mode = ?config.asr.mode,
        languages = ?config.asr.languages,
        "shenava-dict daemon starting"
    );

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_sig = Arc::clone(&shutdown);
    ctrlc::set_handler(move || {
        shutdown_sig.store(true, Ordering::SeqCst);
    })
    .context("failed to install signal handler")?;

    let (tx, rx) = mpsc::channel();
    let hotkey_shutdown = Arc::clone(&shutdown);
    let hotkey_handle = std::thread::Builder::new()
        .name("shenava-hotkey".to_string())
        .spawn(move || {
            if let Err(e) = hotkey.run(tx, hotkey_shutdown) {
                tracing::error!("hotkey listener exited with error: {e}");
            }
        })
        .context("failed to spawn hotkey thread")?;

    let mut controller = DictationController::new(config, asr, audio, injector, notifier);
    let res = controller.run(rx, Arc::clone(&shutdown));
    shutdown.store(true, Ordering::SeqCst);
    let _ = hotkey_handle.join();

    tracing::info!("shenava-dict daemon stopped");
    res.map_err(Into::into)
}

fn cmd_setup(cfg_path: &PathBuf, model: &str, install_service: bool) -> Result<()> {
    let _ = Config::load_or_create(cfg_path)?;
    println!("Config: {}", cfg_path.display());

    println!("Downloading and verifying model '{model}'...");
    let mut last_file = String::new();
    let paths = download_preset(model, |file, done, total| {
        if file != last_file {
            if !last_file.is_empty() {
                println!();
            }
            last_file = file.to_string();
        }
        let pct = if total > 0 {
            (done as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        print!(
            "\r  {file}: {:.1} / {:.1} MiB ({pct:.0}%)",
            done as f64 / (1024.0 * 1024.0),
            total as f64 / (1024.0 * 1024.0)
        );
        let _ = io::stdout().flush();
    })?;
    if !last_file.is_empty() {
        println!();
    }
    println!("Model ready:");
    println!("  ASR: {}", paths.asr.display());
    println!("  VAD: {}", paths.vad.display());

    #[cfg(target_os = "linux")]
    {
        let desktop = dictate_platform::linux::portal_common::ensure_desktop_file()?;
        println!("Desktop entry: {}", desktop.display());
    }

    if install_service {
        install_systemd_user_service()?;
    }

    println!();
    cmd_doctor(cfg_path)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn install_systemd_user_service() -> Result<()> {
    let cfg_home = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".config"))
        })
        .context("cannot determine ~/.config")?;

    let unit_dir = cfg_home.join("systemd").join("user");
    fs::create_dir_all(&unit_dir)?;
    let unit_path = unit_dir.join("shenava-dict.service");

    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_else(|| "%h/.local/bin/shenava-dict".to_string());

    let unit = format!(
        "[Unit]\n\
         Description=Shenava Dictation (Offline Persian/English Speech-to-Text)\n\
         After=graphical-session.target pipewire.service xdg-desktop-portal.service\n\
         PartOf=graphical-session.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         ExecStart={exe} daemon\n\
         Restart=on-failure\n\
         RestartSec=3\n\
         Nice=5\n\
         MemoryHigh=512M\n\
         Environment=RUST_LOG=info\n\
         \n\
         [Install]\n\
         WantedBy=graphical-session.target\n"
    );
    fs::write(&unit_path, unit)?;
    println!("Installed systemd user unit: {}", unit_path.display());

    let status = Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("Reloaded systemd user daemon.");
            println!("Enable & start with: systemctl --user enable --now shenava-dict.service");
        }
        Ok(s) => println!("Warning: `systemctl --user daemon-reload` exited with {s}"),
        Err(e) => println!("Warning: could not run systemctl: {e}"),
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn install_systemd_user_service() -> Result<()> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    let agents = PathBuf::from(home).join("Library").join("LaunchAgents");
    fs::create_dir_all(&agents)?;
    let plist_path = agents.join("io.github.shenavadict.daemon.plist");
    let exe = std::env::current_exe()?
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>io.github.shenavadict.daemon</string>
  <key>ProgramArguments</key><array><string>{exe}</string><string>daemon</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
</dict>
</plist>
"#
    );
    fs::write(&plist_path, plist)?;
    println!("Installed LaunchAgent: {}", plist_path.display());
    println!(
        "Start it now with: launchctl load -w \"{}\"",
        plist_path.display()
    );
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn install_systemd_user_service() -> Result<()> {
    println!("Use the installer's \"start at login\" option on this platform.");
    Ok(())
}

fn cmd_doctor(cfg_path: &PathBuf) -> Result<()> {
    println!("=== shenava-dict doctor ===");
    println!(
        "Config: {} ({})",
        cfg_path.display(),
        if cfg_path.exists() {
            "exists"
        } else {
            "not created yet"
        }
    );
    let config = if cfg_path.exists() {
        Config::load_or_create(cfg_path)?
    } else {
        Config::default()
    };

    match resolve_model_paths(&config.asr.model) {
        Ok(p) => println!(
            "[OK] Model '{}': ASR={} VAD={}",
            config.asr.model,
            p.asr.display(),
            p.vad.display()
        ),
        Err(e) => println!("[!!] Model '{}': {e}", config.asr.model),
    }

    match CpalAudioCapture::new(config.audio.device.clone()).and_then(|c| c.device_info()) {
        Ok(info) => println!(
            "[OK] Audio input: {} ({} Hz, {} ch)",
            info.name, info.sample_rate, info.channels
        ),
        Err(e) => println!("[!!] Audio input: {e}"),
    }

    for item in dictate_platform::diagnose_platform() {
        let tag = if item.ok { "OK" } else { "!!" };
        println!("[{tag}] {}: {}", item.label, item.detail);
    }

    Ok(())
}

fn cmd_model(action: ModelAction) -> Result<()> {
    match action {
        ModelAction::List => {
            for p in PRESETS {
                println!("{}: {}", p.name, p.description);
            }
        }
        ModelAction::Download { preset, dir } => {
            let mut on_prog = |file: &str, done: u64, total: u64| {
                let pct = if total > 0 {
                    (done as f64 / total as f64) * 100.0
                } else {
                    0.0
                };
                print!("\r  {file}: {pct:.0}%");
                let _ = io::stdout().flush();
            };
            let paths = match dir {
                Some(d) => download_preset_to(&preset, &d, &mut on_prog)?,
                None => download_preset(&preset, &mut on_prog)?,
            };
            println!(
                "\nDownloaded:\n  {}\n  {}",
                paths.asr.display(),
                paths.vad.display()
            );
        }
        ModelAction::Path => {
            println!("{}", models_dir()?.display());
        }
    }
    Ok(())
}

fn cmd_config(cfg_path: &PathBuf, action: ConfigAction) -> Result<()> {
    match action {
        ConfigAction::Path => println!("{}", cfg_path.display()),
        ConfigAction::Init => {
            let _ = Config::load_or_create(cfg_path)?;
            println!("Initialized {}", cfg_path.display());
        }
        ConfigAction::Show => {
            let _ = Config::load_or_create(cfg_path)?;
            println!("{}", fs::read_to_string(cfg_path)?);
        }
    }
    Ok(())
}

fn cmd_gui(explicit_cfg: Option<&PathBuf>) -> Result<()> {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|p| {
            p.parent()
                .map(|dir| dir.join(format!("shenava-dict-gui{}", std::env::consts::EXE_SUFFIX)))
        })
        .filter(|p| p.is_file());

    let bin = sibling.unwrap_or_else(|| PathBuf::from("shenava-dict-gui"));
    let mut cmd = Command::new(&bin);
    if let Some(cfg) = explicit_cfg {
        cmd.arg("--config").arg(cfg);
    }

    cmd.spawn().with_context(|| {
        format!(
            "failed to launch '{}' (build with `cargo build --release --workspace` or install shenava-dict-gui)",
            bin.display()
        )
    })?;
    Ok(())
}

fn cmd_test_file(cfg_path: &PathBuf, wav_path: &PathBuf, langs: Vec<String>) -> Result<()> {
    let config = Config::load_or_create(cfg_path)?;
    let paths = resolve_model_paths(&config.asr.model)?;
    let engine = TinyAsrEngine::new(paths.asr, paths.vad, config.asr.threads, config.asr.mode);
    let supported = engine.supported_languages()?;
    let samples = read_wav_16k_mono(wav_path)?;
    let use_langs = if langs.is_empty() {
        config.asr.languages.clone()
    } else {
        langs
    };
    let tr = engine.transcribe(&samples, &use_langs, config.asr.beam)?;
    let rtf = if tr.audio_duration.as_secs_f64() > 0.0 {
        tr.decode_duration.as_secs_f64() / tr.audio_duration.as_secs_f64()
    } else {
        0.0
    };
    println!("Supported languages: {:?}", supported);
    println!(
        "Detected language:   {}",
        tr.language.as_deref().unwrap_or("none")
    );
    println!(
        "Audio duration:      {:.2}s",
        tr.audio_duration.as_secs_f64()
    );
    println!(
        "Decode duration:     {:.0}ms (RTF {:.3})",
        tr.decode_duration.as_secs_f64() * 1000.0,
        rtf
    );
    println!("Transcript:          {}", tr.text);
    Ok(())
}

fn cmd_test_mic(cfg_path: &PathBuf, seconds: u64, langs: Vec<String>) -> Result<()> {
    let config = Config::load_or_create(cfg_path)?;
    let paths = resolve_model_paths(&config.asr.model)?;
    let engine = TinyAsrEngine::new(paths.asr, paths.vad, config.asr.threads, config.asr.mode);
    engine.preload()?;

    let mut audio = CpalAudioCapture::new(config.audio.device.clone())?;
    println!("Recording for {seconds}s — speak now...");
    audio.start()?;
    std::thread::sleep(Duration::from_secs(seconds));
    let samples = audio.stop()?;
    println!(
        "Stopped recording ({} samples). Transcribing...",
        samples.len()
    );

    let use_langs = if langs.is_empty() {
        config.asr.languages.clone()
    } else {
        langs
    };
    let tr = engine.transcribe(&samples, &use_langs, config.asr.beam)?;
    println!("Language:   {}", tr.language.as_deref().unwrap_or("none"));
    println!(
        "Decode:     {:.0}ms",
        tr.decode_duration.as_secs_f64() * 1000.0
    );
    println!("Transcript: {}", tr.text);
    Ok(())
}

fn cmd_test_inject(cfg_path: &PathBuf, text: &str, delay_ms: u64) -> Result<()> {
    let config = Config::load_or_create(cfg_path)?;
    let mut injector = dictate_platform::create_text_injector(&config)?;
    println!(
        "Using '{}' injector. Focus a target input box within {delay_ms}ms...",
        injector.backend_name()
    );
    std::thread::sleep(Duration::from_millis(delay_ms));
    injector.begin_session()?;
    injector.inject_text(text)?;
    injector.end_session()?;
    // Allow delayed clipboard restore thread (if fallback was used) to finish before exit
    std::thread::sleep(Duration::from_millis(
        config.injector.restore_delay_ms + 100,
    ));
    println!("Injected.");
    Ok(())
}
