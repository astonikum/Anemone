#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
base=target/ios
mkdir -p "$base"
if [ ! -f "$base/lib.zip" ]; then
 curl -fsSL 'https://github.com/XTLS/libXray/releases/download/v26.11.9/libxray-apple-cgo.zip' -o "$base/lib.zip"
fi
echo "7c58346709f1856782a48d8f9926fb815c8ad1bbaf9e5d9dec4ee0cd1f41ed6f  $base/lib.zip" | shasum -a 256 -c -
unzip -oq "$base/lib.zip" -d "$base"
sdk=$(xcrun --sdk iphoneos --show-sdk-path)
xcrun swiftc -typecheck -swift-version 5 -sdk "$sdk" -target arm64-apple-ios16.0 -application-extension -I "$base/libxray-apple-cgo/LibXray.xcframework/ios-arm64/Headers" ios/PacketTunnel.swift
xcrun swiftc -typecheck -swift-version 5 -sdk "$sdk" -target arm64-apple-ios16.0 -parse-as-library ios/Anemone.swift
