#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
src=android/app/src
kotlinc "$src/main/java/com/kotoba/ime/"{DictationGate,WritingMode,Transcript,WordList,KotobaNative,OutputMode}.kt \
        "$src/test/java/com/kotoba/ime/"{DictationGate,WritingMode,Transcript,WordList,OutputMode}Test.kt -d "$out"
for test in DictationGate WritingMode Transcript WordList OutputMode; do
  kotlin -classpath "$out" "com.kotoba.ime.${test}TestKt"
done
