#!/usr/bin/env bash
# Only use on a clean test emulator. No IME activation, permission grant or mic input.
set -euo pipefail
cd "$(dirname "$0")/.."
adb shell getprop ro.product.cpu.abi
adb shell grep MemTotal /proc/meminfo
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
result=$(mktemp)
trap 'rm -f "$result"' EXIT
adb shell am instrument -w com.kotoba.ime.smoke/com.kotoba.ime.SmokeTest | tee "$result"
grep -q 'result=KOTOBA_PASS' "$result"
