#!/bin/bash
set -eu
cd "$(dirname "$0")"
export ANDROID_HOME=${ANDROID_HOME:-"$HOME/Library/Android/sdk"}
export ANDROID_NDK_ROOT=${ANDROID_NDK_ROOT:-"$ANDROID_HOME/ndk/27.1.12297006"}
export JAVA_HOME=${JAVA_HOME:-/opt/homebrew/opt/openjdk@17}
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/build-tools/36.0.0:$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/darwin-x86_64/bin:$PATH"
export CC_aarch64_linux_android=aarch64-linux-android28-clang
export AR_aarch64_linux_android=llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
export CARGO_TARGET_DIR=../target
cargo build -j 3 --target aarch64-linux-android
mkdir -p out/classes lib/arm64-v8a
if [ ! -f ../bin/android.zip ]; then
 mkdir -p ../bin
 curl -fsSL https://github.com/XTLS/Xray-core/releases/download/v26.11.9/Xray-android-arm64-v8a.zip -o ../bin/android.zip
fi
echo 'edcefc25b9b3195b11e18624c8269a969d6aabc39c6298a9a5ab29de15d46f3b  ../bin/android.zip' | shasum -a 256 -c -
unzip -p ../bin/android.zip xray > lib/arm64-v8a/libxray.so
llvm-strip -o lib/arm64-v8a/libanemone.so ../target/aarch64-linux-android/debug/libanemone.so
jar="$ANDROID_HOME/platforms/android-36/android.jar"
javac --release 11 -classpath "$jar" -d out/classes java/app/anemone/*.java
d8 --min-api 28 --lib "$jar" --output out out/classes/app/anemone/*.class
aapt2 link -I "$jar" --manifest AndroidManifest.xml -o out/base.apk
(cd out && zip -q base.apk classes.dex)
zip -q out/base.apk lib/arm64-v8a/*.so
zipalign -f 4 out/base.apk out/aligned.apk
if [ ! -f debug.keystore ]; then
 keytool -genkeypair -keystore debug.keystore -storepass android -alias debug -keyalg RSA -validity 3650 -dname CN=Anemone
fi
apksigner sign --ks debug.keystore --ks-pass pass:android --out Anemone.apk out/aligned.apk
apksigner verify Anemone.apk
