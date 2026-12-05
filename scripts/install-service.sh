#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "Building shenava-dict (release)..."
cargo build --release -p dictate-cli

mkdir -p "$HOME/.local/bin"
install -m 0755 target/release/shenava-dict "$HOME/.local/bin/shenava-dict"
echo "Installed binary to $HOME/.local/bin/shenava-dict"

"$HOME/.local/bin/shenava-dict" setup --install-service

echo ""
echo "Done! To enable and start the background service:"
echo "  systemctl --user enable --now shenava-dict.service"
echo "To view logs:"
echo "  journalctl --user -u shenava-dict -f"
