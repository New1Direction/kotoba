#!/usr/bin/env bash
# Build kotoba-core for the tablet ABI, then the APK. Usage: scripts/build.sh [--install]
set -euo pipefail
cd "$(dirname "$0")/.."
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/26.3.11579264}"
export JAVA_HOME="${KOTOBA_JAVA_HOME:-/opt/homebrew/opt/openjdk@17}"  # Gradle 8.11/AGP 8.7 need JDK 17
ABI="${ABI:-armeabi-v7a}"

[ -f android/app/src/main/jniLibs/$ABI/libonnxruntime.so ] || scripts/fetch.sh
cargo ndk -t "$ABI" -P 29 -o android/app/src/main/jniLibs build --release -p kotoba-core
(cd android && ./gradlew --no-daemon -q assembleRelease)
APK=android/app/build/outputs/apk/release/app-release.apk
ls -lh "$APK"
if [ "${1:-}" = "--install" ]; then
  adb install -r "$APK"
  adb shell pm grant com.kotoba.ime android.permission.RECORD_AUDIO
  adb shell ime enable com.kotoba.ime/.KotobaIME
  adb shell ime set com.kotoba.ime/.KotobaIME
fi
