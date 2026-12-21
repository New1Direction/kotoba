#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
src=android/app/src
kotlinc "$src/main/java/com/kotoba/ime/"{DictationGate,WritingMode,Transcript,WordList,KotobaNative,OutputMode,ReviewTrim}.kt \
        "$src/test/java/com/kotoba/ime/"{DictationGate,WritingMode,Transcript,WordList,OutputMode,ReviewTrim}Test.kt -d "$out"
for test in DictationGate WritingMode Transcript WordList OutputMode ReviewTrim; do
  kotlin -classpath "$out" "com.kotoba.ime.${test}TestKt"
done
