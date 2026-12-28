#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-dist}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
version="$(cargo pkgid -p codepad-desktop | sed 's/.*[#@]//')"
export MACOSX_DEPLOYMENT_TARGET=11.0

targets=(aarch64-apple-darwin x86_64-apple-darwin)
rustup target add "${targets[@]}"
for target in "${targets[@]}"; do
    cargo build --locked --release -p codepad-desktop --target "$target"
done

app="$out/CodePad.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/CodePad" \
    target/aarch64-apple-darwin/release/codepad-desktop \
    target/x86_64-apple-darwin/release/codepad-desktop
lipo "$app/Contents/MacOS/CodePad" -verify_arch arm64 x86_64
cp assets/icon.icns "$app/Contents/Resources/CodePad.icns"
cp LICENSE THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
sed "s/__VERSION__/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

dmg="$out/CodePad-$version-macos-universal.dmg"
stage="$(mktemp -d)"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname "CodePad $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg"
rm -rf "$stage"
hdiutil verify "$dmg"
shasum -a 256 "$dmg"
