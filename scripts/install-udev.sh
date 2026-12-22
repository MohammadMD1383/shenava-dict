#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
    echo "Please run with sudo: sudo $0"
    exit 1
fi

TARGET_USER="${SUDO_USER:-${USER:-root}}"
if [[ -n "${PKEXEC_UID:-}" ]]; then
    TARGET_USER="$(id -nu "$PKEXEC_UID")"
fi

cat <<'EOF' > /etc/udev/rules.d/99-shenava-dict-uinput.rules
KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"
EOF

udevadm control --reload-rules
udevadm trigger /dev/uinput || true
usermod -aG input "$TARGET_USER"

echo "Installed /etc/udev/rules.d/99-shenava-dict-uinput.rules and added '$TARGET_USER' to 'input' group."
echo "Log out and log back in (or reboot) for group membership to take effect."
