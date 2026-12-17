#!/bin/bash
# Mount the built image read-only and use an isolated home for the UI smoke test.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(awk -F'"' '/^version *=/{print $2;exit}' Cargo.toml)
dmg="Anemone-$version-arm64.dmg"
(cd dist && shasum -a 256 -c "$dmg.sha256")
work=$(mktemp -d "$PWD/target/check.XXXXXX")
mount="$work/volume"
mkdir "$mount" "$work/home"
hdiutil attach -nobrowse -readonly -mountpoint "$mount" "dist/$dmg"
trap 'hdiutil detach "$mount" && rm -rf "$work"' EXIT
app="$mount/Anemone.app"
bin="$app/Contents/MacOS"
test "$(readlink "$mount/Applications")" = /Applications
test -s "$mount/.VolumeIcon.icns"
test -s "$app/Contents/Resources/Anemone.icns"
test -s "$app/Contents/Resources/Assets.car"
test -z "$(find "$app" \( -name 'profile.json' -o -name 'settings.json' -o -name 'installation' \) -print)"
codesign --verify --deep --strict --verbose=2 "$app"
for name in anemone xray; do
    lipo -verify_arch arm64 "$bin/$name"
    cmp "$bin/$name" "target/Anemone.app/Contents/MacOS/$name"
done
"$bin/xray" version
mkdir -p target/previews
HOME="$work/home" ANEMONE_SNAPSHOT="$PWD/target/previews/first-launch.png" "$bin/anemone"
test -s target/previews/first-launch.png
echo 'Launch from DMG passed.'
