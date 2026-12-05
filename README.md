# shenava-dict

Lightweight, fully offline, press-and-hold speech-to-text service for Linux (with a multiplatform Rust architecture), powered by [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) and [Shenava Rizeh v1.5](https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.5) (60M int4 fine-tuned Persian + English).

## Features

- **Offline & fast**: Runs locally on CPU (~34 MB model, zero cloud calls).
- **Lightweight background footprint**:
  - Microphone stream is opened **only** while the hotkey is held, then immediately closed.
  - Model can auto-unload from RAM after configurable idle timeout (`idle_unload_secs = 300`).
  - Zero-CPU polling (`nix::poll` / `tokio` D-Bus signals) while waiting for hotkey.
- **Works in any input box**: Kitty & terminals, GNOME/GTK apps, Qt apps, browsers, Electron apps.
- **Configurable press-and-hold hotkey**: Supports single keys (`F9`, `RightAlt`, `RightCtrl`, `Pause`) and combos (`Super+Space`, `Ctrl+Alt+D`).
- **Multiplatform workspace**:
  - `dictate-core`: OS-agnostic config, `AsrEngine`, `AudioCapture`, `HotkeyListener`, `TextInjector` traits, model manager, and state machine.
  - `dictate-audio`: Cross-platform `cpal` audio capture + linear resampling.
  - `dictate-platform`: Linux (`evdev`, `uinput`, XDG `GlobalShortcuts` & `RemoteDesktop` portals, `wl-copy`/`xclip`, `wtype`/`xdotool`) with Windows/macOS stubs ready to implement.
  - `dictate-cli`: `shenava-dict` daemon & CLI tools.

## Quick Start

```bash
./scripts/install-service.sh
systemctl --user enable --now shenava-dict.service
```

Check system diagnostics at any time:

```bash
shenava-dict doctor
```

## Optional: Zero-Popup `evdev` + `uinput` Mode (Recommended for Single Keys like `RightAlt`)

On Wayland, GNOME's `GlobalShortcuts` / `RemoteDesktop` portals work out of the box without extra permissions, though single modifier keys (like `RightAlt`) are best handled via `evdev` and `uinput` with zero portal dialogs:

```bash
sudo ./scripts/install-udev.sh
# Log out and back in for the `input` group to apply
```

## Configuration

Config lives at `~/.config/shenava-dict/config.toml` (auto-created on first run):

```toml
[hotkey]
backend = "auto"
key = "F9" # or "RightAlt", "Super+Space", etc.
min_hold_ms = 200
max_duration_secs = 60

[asr]
model = "shenava-rizeh-v1.5"
languages = ["fa", "en"]
mode = "full"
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
