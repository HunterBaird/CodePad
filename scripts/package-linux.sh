#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-dist}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
version="$(cargo pkgid -p codepad-desktop | sed 's/.*[#@]//')"
case "$(uname -m)" in
    x86_64) arch=x86_64 label=x64 ;;
    aarch64) arch=aarch64 label=arm64 ;;
    *) echo "Unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac
name="CodePad-$version-linux-$label"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cargo build --locked --release -p codepad-desktop
mkdir -p "$work/bin"
install -m755 target/release/codepad-desktop "$work/bin/codepad"
strip "$work/bin/codepad"
install -m644 assets/icon.png "$work/codepad.png"

mkdir -p "$work/$name"
install -m755 "$work/bin/codepad" "$work/$name/codepad"
install -m644 "$work/codepad.png" packaging/linux/codepad.desktop packaging/linux/INSTALL.txt \
    LICENSE THIRD-PARTY-NOTICES.txt "$work/$name/"
tar -C "$work" -czf "$out/$name.tar.gz" "$name"

cargo deb -p codepad-desktop --no-build --output "$out/$name.deb"

linuxdeploy="${LINUXDEPLOY:-$work/linuxdeploy-$arch.AppImage}"
if [ ! -x "$linuxdeploy" ]; then
    tag=1-alpha-20251107-1
    expected=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
    [ "$arch" = x86_64 ] || { echo "Set LINUXDEPLOY for $arch" >&2; exit 1; }
    curl -fsSL -o "$linuxdeploy" \
        "https://github.com/linuxdeploy/linuxdeploy/releases/download/$tag/linuxdeploy-$arch.AppImage"
    echo "$expected  $linuxdeploy" | sha256sum -c -
    chmod +x "$linuxdeploy"
fi
export APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$arch"
export LDAI_OUTPUT="$out/$name.AppImage" OUTPUT="$out/$name.AppImage"
mkdir -p "$work/AppDir/usr/share/doc/codepad"
install -m644 LICENSE THIRD-PARTY-NOTICES.txt "$work/AppDir/usr/share/doc/codepad/"
(cd "$work" && "$linuxdeploy" --appdir AppDir \
    --executable bin/codepad \
    --desktop-file "$OLDPWD/packaging/linux/codepad.desktop" \
    --icon-file codepad.png \
    --output appimage)

(cd "$out" && sha256sum "$name.tar.gz" "$name.deb" "$name.AppImage")
