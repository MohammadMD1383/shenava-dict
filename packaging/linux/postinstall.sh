#!/bin/sh
# Never fail the package transaction: containers have no udev.
udevadm control --reload-rules >/dev/null 2>&1 || true
udevadm trigger /dev/uinput >/dev/null 2>&1 || true
cat <<'MSG'
shenava-dict installed. To finish, as your normal user:
  sudo usermod -aG input "$USER"   # then log out and back in
  shenava-dict setup               # downloads the speech model
  systemctl --user enable --now shenava-dict.service
MSG
exit 0
