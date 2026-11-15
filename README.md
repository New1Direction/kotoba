# Kotoba

Offline hold-to-talk dictation keyboard for Android. All speech logic is Rust
(`kotoba-core`): Moonshine via [transcribe-rs](https://github.com/cjpais/transcribe-rs)
on ONNX Runtime, Silero VAD, AGC, JNI. Kotlin is only the `InputMethodService`
shell, audio capture, and a setup screen.

Target: ZTE K87CA, Android 10, **armeabi-v7a** (4× Cortex-A53 @ 1.3 GHz, 2 GB RAM).

## Layout

```
kotoba-core/        Rust cdylib (libkotoba_core.so) + host tests
  src/lib.rs        Kotoba engine: batch + incremental streaming
  src/vad.rs        Silero trim (batch) and online gate (streaming)
  src/agc.rs        causal gain control (quiet / far-field mics)
  src/jni_api.rs    JNI exports, catch_unwind on every entry point
vendor/transcribe-rs  transcribe-rs 0.3.12 + local patches (see PATCHES.md)
android/            Gradle project (AGP 8.7, minSdk 29, no AndroidX)
scripts/fetch.sh    models + ONNX Runtime (AAR -> jniLibs, macOS dylib for tests)
scripts/build.sh    cargo-ndk + gradle; --install also enables the IME
```

## Build

```bash
scripts/fetch.sh                       # ~350 MB: models, ORT 1.32 AAR, host ORT 1.24.1
cargo test --release -p kotoba-core    # host tests on WAV fixtures
scripts/build.sh --install             # APK -> tablet, grant mic, ime enable + set
```

Needs: rustup target `armv7-linux-androideabi`, `cargo-ndk`, Android SDK
(platform 34, build-tools 34), NDK 26.3, JDK 17.

ONNX Runtime is loaded at runtime (`ort` `load-dynamic`): the app passes
`nativeLibraryDir/libonnxruntime.so` and Rust sets `ORT_DYLIB_PATH` before the
first session.

## JNI (`com.kotoba.ime.KotobaNative`)

| call | |
|---|---|
| `init(modelDir, vadPath, ortLib, threads, accel): Long` | 0 on failure, see `lastError()` |
| `transcribe(h, FloatArray): String` | one-shot, VAD-trimmed |
| `streamBegin(h)` / `streamPush(h, pcm, allowPartial): String?` / `streamEnd(h): String` | incremental; partial text or null |
| `free(h)` | |

Errors come back as strings prefixed with U+0001; panics never cross FFI.

## Results on the tablet (2026-11-15)

Six TTS sentences (2.2–3.3 s), replayed in real time on-device
(`adb shell am start -n com.kotoba.ime/.SetupActivity --ez bench true --es threads 1,2`).
Latency = finger-up → final text.

| model | threads | median | max | accuracy | live partials |
|---|---|---|---|---|---|
| **moonshine-tiny-streaming (fp32 decoder)** — default | 1 | **1.65 s** | 2.4 s | 6/6 exact | yes (2–3 per sentence) |
| moonshine-tiny-streaming (fp32 decoder) | 2 | 2.3 s | 2.4 s | 6/6 | fewer (CPU-bound) |
| moonshine-tiny batch fp32 | 2 | **1.53 s** | 1.8 s | 6/6 | no |
| moonshine-tiny batch fp32 | 1 | 1.9 s | 2.4 s | 6/6 | no |
| moonshine-tiny batch int8 | 4 | 5.4 s | 8.3 s | 3/6 | no |
| moonshine-tiny-streaming int8 (handy.computer) | 4 | ~5.3 s after 28 s of push work | | 6/6 | no (12× slower than real time) |

Over-the-air (Mac speaker at 25 % volume → tablet mic), Cromite address bar and a
multi-line text field: 1.1–3.4 s release→text; most sentences exact,
some word errors at that low SNR.

What mattered on this CPU:
- **fp32, not int8.** ORT's armv7 MLAS has no fast int8 path: int8 was 2.3×
  slower than fp32 for batch tiny and noticeably less accurate.
- **Fewer threads.** 4 intra-op threads on 4 cores (plus mic + worker threads)
  is slower than 1–2.
- **Batch the streaming encoder.** Each encoder call re-encodes a 96-frame left
  context; encoding every ~0.4 s instead of every 100 ms made streaming keep up
  with real time.
- **Skip partials when behind.** The IME coalesces queued audio and only asks
  for a partial when the worker is caught up.
- XNNPACK EP: no measurable gain over the CPU EP for these graphs.

## Debugging

- `adb logcat -s kotoba` — `LATENCY …` per utterance, `final flush=… decode=…`.
- `adb shell touch /sdcard/Android/data/com.kotoba.ime/files/debug` — each
  capture is saved to `last.wav` in that folder (delete the flag to stop).
