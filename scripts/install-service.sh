#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "Building shenava-dict & shenava-dict-gui (release)..."
cargo build --release --workspace

mkdir -p "$HOME/.local/bin"
install -m 0755 target/release/shenava-dict "$HOME/.local/bin/shenava-dict"
echo "Installed binary to $HOME/.local/bin/shenava-dict"

if [[ -x target/release/shenava-dict-gui ]]; then
    install -m 0755 target/release/shenava-dict-gui "$HOME/.local/bin/shenava-dict-gui"
    echo "Installed GUI to $HOME/.local/bin/shenava-dict-gui"
    mkdir -p "$HOME/.local/share/applications"
    sed "s|^Exec=.*|Exec=$HOME/.local/bin/shenava-dict-gui|" \
        desktop/io.github.shenavadict.Settings.desktop \
        > "$HOME/.local/share/applications/io.github.shenavadict.Settings.desktop"
    chmod 0644 "$HOME/.local/share/applications/io.github.shenavadict.Settings.desktop"
fi

"$HOME/.local/bin/shenava-dict" setup --install-service

echo ""
echo "Done! To enable and start the background service:"
echo "  systemctl --user enable --now shenava-dict.service"
echo "To view logs:"
echo "  journalctl --user -u shenava-dict -f"
