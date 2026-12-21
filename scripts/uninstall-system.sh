#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
    echo "Please run with sudo: sudo $0"
    exit 1
fi

rm -f /usr/local/bin/shenava-dict
rm -f /usr/local/bin/shenava-dict-gui
rm -f /usr/local/lib/systemd/user/shenava-dict.service
rm -f /usr/local/share/applications/io.github.shenavadict.Daemon.desktop
rm -f /usr/local/share/applications/io.github.shenavadict.Settings.desktop
rm -rf /usr/local/share/shenava-dict
rm -rf /etc/shenava-dict
rm -f /etc/udev/rules.d/99-shenava-dict-uinput.rules

udevadm control --reload-rules || true
udevadm trigger /dev/uinput || true

echo "Removed systemwide shenava-dict files."
echo "If you had enabled the user service, also run (as your normal user):"
echo "  systemctl --user disable --now shenava-dict.service || true"
echo "  systemctl --user daemon-reload"
