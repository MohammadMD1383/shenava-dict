# shenava-dict

Lightweight, fully offline, press-and-hold speech-to-text service for Linux (with a multiplatform Rust architecture), powered by [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) and [Shenava Rizeh v1.5](https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.5) (60M int4 fine-tuned Persian + English).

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
  - `dictate-platform`: Linux (`evdev`, `uinput`, XDG `GlobalShortcuts` & `RemoteDesktop` portals, `wl-copy`/`xclip`, `wtype`/`xdotool`) with Windows/macOS stubs ready to implement.
  - `dictate-cli`: `shenava-dict` daemon & CLI tools.
  - `dictate-gui`: `shenava-dict-gui` GPU-accelerated (GPUI) settings & diagnostics app.

## Quick Start (Systemwide Install)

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
model = "shenava-rizeh-v1.5"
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

## License

GPL-3.0-or-later (matching `tinyasr` and `Shenava-Rizeh-v1.5`).
