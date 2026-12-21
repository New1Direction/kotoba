#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
: "${ORT_DYLIB_PATH:?Set ORT_DYLIB_PATH to the host ONNX Runtime shared library}"
cargo build --locked --release -p kotoba-core
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
kotlinc android/app/src/main/java/com/kotoba/ime/{KotobaNative,Transcript,OutputMode,DeviceCheck}.kt scripts/TestSpeech.kt -d "$out"
lib=$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)
kotlin "-J-Djava.library.path=$lib" -classpath "$out" com.kotoba.ime.TestSpeechKt
