#!/usr/bin/env bash
# Personal preserves the original app ID. Beta installs separately.
set -euo pipefail
cd "$(dirname "$0")/.."
export ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/opt/homebrew/share/android-commandlinetools}}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/26.3.11579264}"
export JAVA_HOME="${KOTOBA_JAVA_HOME:-${JAVA_HOME:-/opt/homebrew/opt/openjdk@17}}"
export ABI="${ABI:-armeabi-v7a,arm64-v8a}"
variant=personal
package=com.kotoba.ime
task=assemblePersonal
install=false
for arg in "$@"; do
  if [[ ("$arg" == --release || "$arg" == --beta) && "$variant" != personal ]]; then
    echo "Choose a single build type." >&2; exit 2
  fi
  case "$arg" in
    --release) variant=release; package=com.kotoba.ime; task=assembleRelease ;;
    --beta) variant=beta; package=com.kotoba.ime.beta; task=assembleBeta ;;
    --install) install=true ;;
    *) echo "Usage: scripts/build.sh [--beta | --release] [--install]" >&2; exit 2 ;;
  esac
done

if [[ "$variant" == release ]]; then
  if $install || [[ "$ABI" != "armeabi-v7a,arm64-v8a" ]]; then
    echo "Release builds require both ARM ABIs and a separate owner signing step before installation." >&2
    exit 2
  fi
fi
scripts/fetch.sh
IFS=, read -ra abis <<< "$ABI"
targets=()
for abi in "${abis[@]}"; do targets+=(-t "$abi"); done
# NDK 26 needs explicit alignment for 16 KiB Android arm64 devices.
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
cargo ndk "${targets[@]}" -P 29 -o android/app/src/main/jniLibs build --locked --release -p kotoba-core
(cd android && ./gradlew --no-daemon -q ":app:$task")
if [[ "$variant" == release ]]; then
  test -s android/app/build/outputs/apk/release/app-release-unsigned.apk
  echo "Unsigned APK ready. Use scripts/sign-release.sh with your release key."
  exit 0
fi
apk=android/app/build/outputs/apk/$variant/app-$variant.apk
scripts/check-apk.sh "$apk" "$package"
if $install; then
  adb install -r "$apk"
  if [[ "$variant" = personal ]]; then
    adb shell pm grant "$package" android.permission.RECORD_AUDIO
    adb shell ime enable "$package/com.kotoba.ime.KotobaIME"
    adb shell ime set "$package/com.kotoba.ime.KotobaIME"
  else
    adb shell am start -n "$package/com.kotoba.ime.SetupActivity"
  fi
fi
