#!/usr/bin/env bash
# Build the Linux tarball, .deb, .rpm and Arch package from target/release.
# Usage: ARCH=amd64|arm64 VERSION=x.y.z packaging/linux/build.sh   (needs nfpm on PATH)
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
: "${ARCH:?}" "${VERSION:?}"
export ARCH VERSION

rm -rf dist
stage=dist/stage
install -Dm755 target/release/shenava-dict "$stage/usr/bin/shenava-dict"
install -Dm755 target/release/shenava-dict-gui "$stage/usr/bin/shenava-dict-gui"
mkdir -p "$stage/usr/lib/systemd/user" "$stage/usr/share/applications" "$stage/usr/lib/udev/rules.d"
sed 's|/usr/local/bin/|/usr/bin/|' systemd/shenava-dict.service > "$stage/usr/lib/systemd/user/shenava-dict.service"
sed 's|/usr/local/bin/|/usr/bin/|' desktop/io.github.shenavadict.Settings.desktop \
    > "$stage/usr/share/applications/io.github.shenavadict.Settings.desktop"
echo 'KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"' \
    > "$stage/usr/lib/udev/rules.d/99-shenava-dict-uinput.rules"
install -Dm644 LICENSE "$stage/usr/share/licenses/shenava-dict/LICENSE"

for fmt in deb rpm archlinux; do
    nfpm package -f packaging/linux/nfpm.yaml -p "$fmt" -t dist/
done

name="shenava-dict-$VERSION-linux-$ARCH"
mkdir -p "dist/$name/bin"
cp target/release/shenava-dict target/release/shenava-dict-gui "dist/$name/bin/"
cp -r scripts systemd desktop LICENSE README.md "dist/$name/"
rm "dist/$name/scripts/install-service.sh"   # builds from source; not usable from a tarball
tar -C dist -czf "dist/$name.tar.gz" "$name"
rm -rf "dist/$name" "$stage"
ls -l dist
