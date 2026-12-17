#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
[[ $(uname -m) == arm64 ]] || { echo "Apple Silicon required"; exit 1; }
version=$(awk -F'"' '/^version *=/{print $2;exit}' Cargo.toml)
app="$PWD/target/Anemone.app"
dmg="$PWD/dist/Anemone-$version-arm64.dmg"
mkdir -p bin dist target
stage=$(mktemp -d "$PWD/target/stage.XXXXXX")
trap 'rm -rf "$stage"' EXIT
bundle="$stage/Anemone.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
if [ ! -f bin/core.zip ]; then
 curl -fsSL https://github.com/XTLS/Xray-core/releases/download/v26.11.9/Xray-macos-arm64-v8a.zip -o "$stage/core.zip"
 mv "$stage/core.zip" bin/core.zip
fi
echo '233f0c66681cd0726f81a6b2b6ed6a5710869e312047b522e46ed53035bebd26  bin/core.zip' | shasum -a 256 -c -
unzip -p bin/core.zip xray > "$bundle/Contents/MacOS/xray"
chmod 755 "$bundle/Contents/MacOS/xray"
unzip -p bin/core.zip LICENSE > "$bundle/Contents/Resources/LICENSE-xray"
cp ui/LICENSE-lucide "$bundle/Contents/Resources/"
cp ui/flags/LICENSE "$bundle/Contents/Resources/LICENSE-flags"
bash packaging/icons.sh
cp target/icon-work/compiled/{Anemone.icns,Assets.car} "$bundle/Contents/Resources/"
clang -fobjc-arc -framework AppKit packaging/background.m -o target/icon-work/draw
target/icon-work/draw
cargo build --release --locked -j 4
install -m 755 target/release/anemone "$bundle/Contents/MacOS/anemone"
cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>anemone</string>
<key>CFBundleName</key><string>Anemone</string>
<key>CFBundleDisplayName</key><string>Anemone</string>
<key>CFBundleIdentifier</key><string>app.anemone.client</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Anemone</string>
<key>CFBundleIconName</key><string>Anemone</string>
<key>CFBundleDevelopmentRegion</key><string>ru</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - "$bundle/Contents/MacOS/xray"
codesign --force --sign - "$bundle"
codesign --verify --deep --strict "$bundle"
if [ -e "$app" ]; then mv "$app" "$stage/previous.app"; fi
mv "$bundle" "$app"
uvx dmgbuild==2.0.0 -s packaging/dmg.py "Anemone" "$stage/Anemone.dmg"
hdiutil verify "$stage/Anemone.dmg"
mv "$stage/Anemone.dmg" "$dmg"
(cd dist && shasum -a 256 "$(basename "$dmg")" > "$(basename "$dmg").sha256")
echo "$dmg"
