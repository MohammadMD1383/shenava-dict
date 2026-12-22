# shenava-dict

[![CI](https://github.com/MohammadMD1383/shenava-dict/actions/workflows/ci.yml/badge.svg)](https://github.com/MohammadMD1383/shenava-dict/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/MohammadMD1383/shenava-dict)](https://github.com/MohammadMD1383/shenava-dict/releases/latest)

Lightweight, fully offline, press-and-hold speech-to-text service for Linux, with experimental Windows and macOS support, powered by [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) and [Shenava Rizeh v1.6](https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6) (60M int4 fine-tuned Persian + English).

## Features

- **Offline & fast**: Runs locally on CPU (~34 MB model, zero cloud calls).
- **Lightweight background footprint**:
  - Microphone stream is opened **only** while the hotkey is held, then immediately closed.
  - Model can auto-unload from RAM after configurable idle timeout (`idle_unload_secs = 300`).
  - Zero-CPU polling (`nix::poll` / `tokio` D-Bus signals) while waiting for hotkey.
- **Works in any input box without touching your clipboard**: Direct UTF-8 typing via a dynamic **IBus** engine (with live underlined preedit & autocorrect in Kitty, GNOME/GTK, Qt, and browsers), plus automatic `uinput` / `RemoteDesktop` portal / `wtype` / `xdotool` fallback for non-IME apps.
- **Live streaming & autocorrect**: Types words as you speak while holding the key, and automatically updates/corrects earlier words in-place as `tinyasr` refines context.
- **Configurable press-and-hold hotkey**: Supports single keys (`RightAlt`, `F9`, `RightCtrl`, `Pause`) and combos (`Super+Space`, `Ctrl+Alt+D`).
- **Multiplatform workspace**:
  - `dictate-core`: OS-agnostic config, `AsrEngine`, `AudioCapture`, `HotkeyListener`, `TextInjector` traits, model manager, and state machine.
  - `dictate-audio`: Cross-platform `cpal` audio capture + linear resampling.
  - `dictate-platform`: Linux (`evdev`, `uinput`, XDG `GlobalShortcuts` & `RemoteDesktop` portals, `wl-copy`/`xclip`, `wtype`/`xdotool`) plus experimental Windows (`WH_KEYBOARD_LL`, `SendInput`) and macOS (`CGEventTap`) backends.
  - `dictate-cli`: `shenava-dict` daemon & CLI tools.
  - `dictate-gui`: `shenava-dict-gui` GPU-accelerated (GPUI) settings & diagnostics app.

## Install

Download from the [latest release](https://github.com/MohammadMD1383/shenava-dict/releases/latest). `SHA256SUMS` lists the checksums.

### Linux (x86_64 and ARM64, glibc 2.35+)

| Distribution | Command |
| --- | --- |
| Debian / Ubuntu | `sudo apt install ./shenava-dict_*.deb` |
| Fedora | `sudo dnf install ./shenava-dict-*.rpm` |
| Arch | `sudo pacman -U ./shenava-dict-*.pkg.tar.zst` |
| Other | unpack the `.tar.gz`, then `sudo ./scripts/install-system.sh` |

After installing a package, as your normal user:

```bash
sudo usermod -aG input "$USER"   # then log out and back in
shenava-dict setup               # downloads the speech model
systemctl --user enable --now shenava-dict.service
```

### Windows (x86_64, experimental)

Run `shenava-dict-*-windows-x86_64-setup.exe`. Tick "Start dictation when I sign in" if wanted, and let it download the model at the end. The hotkey can't reach windows running as administrator.

### macOS (Apple silicon and Intel, experimental)

Open the `.dmg` and drag **Shenava Dictation** to Applications. The app is not notarized, so allow it under System Settings → Privacy & Security after the first launch. Then:

```bash
cd "/Applications/Shenava Dictation.app/Contents/MacOS"
./shenava-dict setup --install-service
launchctl load -w ~/Library/LaunchAgents/io.github.shenavadict.daemon.plist
```

Grant **Input Monitoring**, **Accessibility** and **Microphone** access when asked, then restart the daemon.

> Windows and macOS are built and unit-tested in CI but have not been tried on real hardware. Please report problems.

## Build from source (Linux, systemwide)

```bash
cargo build --release --workspace
sudo ./scripts/install-system.sh
# Log out and back in so the `input` group applies for RightAlt, then:
systemctl --user daemon-reload
systemctl --user enable --now shenava-dict.service
```

Check system diagnostics at any time:

```bash
shenava-dict doctor
```

To uninstall systemwide:

```bash
systemctl --user disable --now shenava-dict.service || true
sudo ./scripts/uninstall-system.sh
```

## Per-User Install (Alternative)

```bash
./scripts/install-service.sh
systemctl --user enable --now shenava-dict.service
```

## Configuration

You can configure everything graphically via **Shenava Dictation Settings** in your app launcher, or run:

```bash
shenava-dict gui
# or directly:
shenava-dict-gui
```

The GUI lets you manage the systemd user service (start/stop/restart/auto-start & logs), record a press-and-hold hotkey interactively, download/verify models, pick a microphone, test live dictation, and inspect diagnostics.

Config lives at `~/.config/shenava-dict/config.toml` (auto-created on first run):

```toml
[hotkey]
backend = "auto"
key = "RightAlt" # requires `scripts/install-udev.sh` on Wayland; or use "F9" / "Super+Space"
min_hold_ms = 200
release_tail_ms = 280
max_duration_secs = 0 # 0 = unlimited

[asr]
model = "shenava-rizeh"
languages = ["fa", "en"]
mode = "streaming" # or "full"
stream_interval_ms = 160
beam = 4
threads = 2
idle_unload_secs = 300
```

## Testing

```bash
shenava-dict test-file sample.wav
shenava-dict test-mic --seconds 5
shenava-dict test-inject "سلام دنیا" --delay-ms 2000
```

## Staying up to date

- **Model:** the default `shenava-rizeh` follows the Rizeh release bundled with the app. A weekly workflow opens a pull request when a newer one is published. After updating the app, the daemon downloads the new model and keeps using the old one if it can't.
- **Engine and libraries:** Dependabot opens weekly pull requests for `tinyasr`, the other crates, the Rust toolchain and GitHub Actions.

## Releasing

Set `version` in `Cargo.toml`, then push a matching `v<version>` tag. The Release workflow builds, smoke-tests and publishes every installer.

## License

GPL-3.0-or-later (matching `tinyasr` and `Shenava-Rizeh-v1.5`).
