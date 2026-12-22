// No console window next to the GUI on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod text_input;
mod theme;
mod widgets;

use std::path::PathBuf;

use clap::Parser;
use dictate_core::Config;
use gpui::{AppContext, Focusable, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use tracing_subscriber::EnvFilter;

use crate::app::SettingsApp;

#[derive(Parser)]
#[command(
    name = "shenava-dict-gui",
    version,
    about = "Graphical settings manager for Shenava Dictation"
)]
struct Cli {
    /// Override path to config.toml
    #[arg(long)]
    config: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let cli = Cli::parse();
    let cfg_path = match cli.config {
        Some(p) => p,
        None => Config::default_path()?,
    };

    let (initial_cfg, startup_err) = match Config::load_or_create(&cfg_path) {
        Ok(cfg) => (cfg, None),
        Err(e) => (
            Config::default(),
            Some(format!(
                "Could not load {}: {e}. Showing defaults.",
                cfg_path.display()
            )),
        ),
    };

    #[cfg(target_os = "linux")]
    if !has_vulkan_icd() {
        eprintln!(
            "shenava-dict-gui: no Vulkan ICD driver found (required by GPUI).\n\
             Install the Vulkan driver for your GPU and re-run:\n\
             - Arch Linux: sudo pacman -S vulkan-intel   (or vulkan-radeon / vulkan-nouveau / vulkan-swrast)\n\
             - Debian/Ubuntu: sudo apt install mesa-vulkan-drivers\n\
             - Fedora: sudo dnf install mesa-vulkan-drivers"
        );
        std::process::exit(1);
    }

    gpui_platform::application().run(move |cx| {
        let bounds = WindowBounds::centered(None, size(px(1060.0), px(720.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(bounds),
            titlebar: Some(TitlebarOptions {
                title: Some("Shenava Dictation — Settings".into()),
                ..Default::default()
            }),
            app_id: Some("io.github.shenavadict.Settings".to_string()),
            window_min_size: Some(size(px(780.0), px(540.0))),
            ..Default::default()
        };

        let cfg_path_clone = cfg_path.clone();
        let cfg_clone = initial_cfg.clone();
        let err_clone = startup_err.clone();

        let open = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| SettingsApp::new(cx, cfg_path_clone, cfg_clone, err_clone));
            let focus = view.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            view
        });
        cx.spawn(async move |cx| {
            if let Err(e) = open.await {
                tracing::error!("failed to open settings window: {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });

    Ok(())
}

#[cfg(target_os = "linux")]
fn has_vulkan_icd() -> bool {
    for var in ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"] {
        if let Ok(val) = std::env::var(var)
            && val
                .split(':')
                .any(|p| !p.is_empty() && std::path::Path::new(p).exists())
        {
            return true;
        }
    }

    let mut dirs = vec![
        PathBuf::from("/usr/share/vulkan/icd.d"),
        PathBuf::from("/etc/vulkan/icd.d"),
    ];
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        dirs.push(PathBuf::from(home).join(".local/share/vulkan/icd.d"));
    }

    dirs.into_iter().any(|dir| {
        std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry
                    .path()
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            })
    })
}
