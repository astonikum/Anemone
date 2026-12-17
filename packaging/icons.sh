#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
out="$PWD/target/icon-work"
mkdir -p "$out/compiled"
xcrun actool "$PWD/packaging/Anemone.icon" --compile "$out/compiled" \
    --app-icon Anemone --platform macosx --minimum-deployment-target 13.0 \
    --target-device mac --output-partial-info-plist "$out/asset-info.plist" \
    --output-format human-readable-text --warnings --errors
test -s "$out/compiled/Assets.car"
test -s "$out/compiled/Anemone.icns"
