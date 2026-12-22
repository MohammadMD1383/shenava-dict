#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
    echo "Please run with sudo: sudo $0"
    exit 1
fi

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Release tarballs ship prebuilt binaries in bin/; a source checkout uses target/release.
BIN_DIR="$ROOT_DIR/bin"
[[ -x "$BIN_DIR/shenava-dict" ]] || BIN_DIR="$ROOT_DIR/target/release"
BIN_SRC="$BIN_DIR/shenava-dict"
GUI_SRC="$BIN_DIR/shenava-dict-gui"
TARGET_USER="${SUDO_USER:-${USER:-root}}"
if [[ -n "${PKEXEC_UID:-}" ]]; then
    TARGET_USER="$(id -nu "$PKEXEC_UID")"
fi

if [[ ! -x "$BIN_SRC" ]]; then
    echo "Release binary not found at $BIN_SRC"
    echo "Build it first as your normal user: cargo build --release --workspace"
    exit 1
fi

install -Dm 0755 "$BIN_SRC" /usr/local/bin/shenava-dict
if [[ -x "$GUI_SRC" ]]; then
    install -Dm 0755 "$GUI_SRC" /usr/local/bin/shenava-dict-gui
    install -Dm 0644 "$ROOT_DIR/desktop/io.github.shenavadict.Settings.desktop" /usr/local/share/applications/io.github.shenavadict.Settings.desktop
fi
install -Dm 0644 "$ROOT_DIR/systemd/shenava-dict.service" /usr/local/lib/systemd/user/shenava-dict.service

install -d -m 0755 /usr/local/share/applications
cat <<'EOF' > /usr/local/share/applications/io.github.shenavadict.Daemon.desktop
[Desktop Entry]
Type=Application
Name=Shenava Dictation
Comment=Offline Persian and English speech-to-text service
Exec=/usr/local/bin/shenava-dict daemon
NoDisplay=true
Categories=Utility;Accessibility;
EOF
chmod 0644 /usr/local/share/applications/io.github.shenavadict.Daemon.desktop

install -d -m 0755 /etc/shenava-dict
if [[ ! -f /etc/shenava-dict/config.toml ]]; then
    /usr/local/bin/shenava-dict config init --config /etc/shenava-dict/config.toml
    chmod 0644 /etc/shenava-dict/config.toml
fi

install -d -m 0755 /usr/local/share/shenava-dict/models
/usr/local/bin/shenava-dict model download shenava-rizeh-v1.5 --dir /usr/local/share/shenava-dict/models
chmod 0644 /usr/local/share/shenava-dict/models/*

cat <<'EOF' > /etc/udev/rules.d/99-shenava-dict-uinput.rules
KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"
EOF
udevadm control --reload-rules
udevadm trigger /dev/uinput || true
if [[ -n "$TARGET_USER" && "$TARGET_USER" != "root" ]]; then
    usermod -aG input "$TARGET_USER"
fi

echo ""
echo "Systemwide installation complete!"
echo "Next steps (as your normal user '$TARGET_USER'):"
echo "  1. Log out and log back in (or reboot) so the 'input' group takes effect for RightAlt."
echo "  2. Enable and start the service:"
echo "       systemctl --user daemon-reload"
echo "       systemctl --user enable --now shenava-dict.service"
echo "  3. Verify:"
echo "       shenava-dict doctor"
