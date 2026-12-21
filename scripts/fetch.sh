#!/usr/bin/env bash
# Fetch models + ONNX Runtime binaries. Idempotent. Outputs are gitignored.
set -euo pipefail
cd "$(dirname "$0")/.."

ORT_VER=1.32.0
ABI="${ABI:-armeabi-v7a,arm64-v8a}"
M=models
mkdir -p "$M" third_party

get() { # url dest
  [ -s "$2" ] && return 0
  echo "fetch $2"
  curl -fL --retry 3 -o "$2.part" "$1" && mv "$2.part" "$2"
}

# --- Moonshine tiny (non-streaming), onnx-community export ---
HF=https://huggingface.co/onnx-community/moonshine-tiny-ONNX/resolve/main
mkdir -p $M/moonshine-tiny
get $HF/tokenizer.json                        $M/moonshine-tiny/tokenizer.json
get $HF/onnx/encoder_model.onnx               $M/moonshine-tiny/encoder_model.onnx
get $HF/onnx/decoder_model_merged.onnx        $M/moonshine-tiny/decoder_model_merged.onnx
# transcribe-rs resolves Quantization::Int8 as {name}.int8.onnx
get $HF/onnx/encoder_model_int8.onnx          $M/moonshine-tiny/encoder_model.int8.onnx
get $HF/onnx/decoder_model_merged_int8.onnx   $M/moonshine-tiny/decoder_model_merged.int8.onnx

# --- Moonshine tiny streaming (en) ---
get https://blob.handy.computer/moonshine-tiny-streaming-en.tar.gz third_party/mts.tar.gz
scripts/verify-assets.sh third_party/mts.tar.gz
if [ ! -s "$M/moonshine-tiny-streaming-en/tokenizer.bin" ]; then
  tar -xzf third_party/mts.tar.gz -C $M
fi

# --- Moonshine tiny streaming, official export (fp32 decoder/adapter/cross_kv).
# The handy.computer build above is fully int8, which is ~5x slower on 32-bit
# ARM (no fast int8 kernels in ORT's armv7 MLAS). Reuses its tokenizer.bin.
OFF=https://huggingface.co/moonshine-ai/moonshine-streaming/resolve/main/onnx/tiny
D=$M/moonshine-tiny-streaming-en-f32
mkdir -p $D
for f in adapter cross_kv decoder_kv encoder frontend; do get $OFF/$f.ort $D/$f.ort; done
get $OFF/streaming_config.json $D/streaming_config.json
cp $M/moonshine-tiny-streaming-en/tokenizer.bin $D/

# --- Silero VAD v4 (h/c LSTM interface used by transcribe-rs) ---
get https://blob.handy.computer/silero_vad_v4.onnx $M/silero_vad_v4.onnx

# --- ONNX Runtime for Android: extract jni/<abi>/libonnxruntime.so from the AAR ---
AAR=third_party/onnxruntime-android-$ORT_VER.aar
get https://repo1.maven.org/maven2/com/microsoft/onnxruntime/onnxruntime-android/$ORT_VER/onnxruntime-android-$ORT_VER.aar "$AAR"
scripts/verify-assets.sh
IFS=, read -ra abis <<< "$ABI"
for abi in "${abis[@]}"; do
  case "$abi" in arm64-v8a|armeabi-v7a|x86_64) ;; *) echo "Unsupported ABI $abi" >&2; exit 1 ;; esac
  mkdir -p "android/app/src/main/jniLibs/$abi"
  unzip -o -j -q "$AAR" "jni/$abi/libonnxruntime.so" -d "android/app/src/main/jniLibs/$abi/"
done

# --- ONNX Runtime for the host (macOS arm64) for `cargo test` ---
# 1.24.1, not $ORT_VER: the 1.32 macOS build auto-selects the CoreML EP, which
# rejects the streaming decoder's empty initial KV cache. (ort needs API >= 24.)
HOST_ORT_VER="${HOST_ORT_VER:-1.24.1}"
if [ "$(uname -s)" = Darwin ] && [ ! -d third_party/onnxruntime-osx-arm64-$HOST_ORT_VER ]; then
  get https://github.com/microsoft/onnxruntime/releases/download/v$HOST_ORT_VER/onnxruntime-osx-arm64-$HOST_ORT_VER.tgz third_party/ort-host-$HOST_ORT_VER.tgz
  tar -xzf third_party/ort-host-$HOST_ORT_VER.tgz -C third_party
fi

echo "done."
du -sh $M/* android/app/src/main/jniLibs/*/*.so 2>/dev/null
