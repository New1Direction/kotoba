# Kotoba

Offline hold-to-talk dictation keyboard for Android. All speech logic is Rust
(`kotoba-core`): Moonshine via [transcribe-rs](https://github.com/cjpais/transcribe-rs)
on ONNX Runtime, Silero VAD, AGC, JNI. Kotlin is only the `InputMethodService`
shell, audio capture, and a setup screen.

Status: a personal build for one tablet. It works there. There is no
release APK and no store listing; you build it yourself. The app asks for the
microphone and nothing else: it has no internet permission, and the models
are packaged inside the APK.

After the recogniser, a rules-only [text pass](#text-pass) cleans the result:
personal dictionary, "um" removal, spoken commands, Harper grammar, and
field-aware endings. No second model, so it fits the 2 GB tablet.

Target: ZTE K87CA, Android 10, **armeabi-v7a** (4× Cortex-A53 @ 1.3 GHz, 2 GB RAM).

## Layout

```
kotoba-core/        Rust cdylib (libkotoba_core.so) + host tests
  src/lib.rs        Kotoba engine: batch + incremental streaming
  src/vad.rs        Silero trim (batch) and online gate (streaming)
  src/agc.rs        causal gain control (quiet / far-field mics)
  src/polish.rs     Harper grammar/casing pass on the final text
  src/dict.rs       personal dictionary: replacements and fixed spellings
  src/refine.rs     the text pass: fillers, dictionary, commands, Harper, field mode
  src/jni_api.rs    JNI exports, catch_unwind on every entry point
  src/c_api.rs      Desktop C ABI for one-shot recognition, streams and VAD
  include/kotoba.h  C and C++ header with stream ownership rules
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
| `polish(h, text, textBeforeCursor): String` | Harper pass on a final transcript |
| `refine(h, text, textBeforeCursor, flags): String` | the whole [text pass](#text-pass); a leading U+0002 means "undo the last dictation first" |
| `setDictionary(h, text): Int` | replace the word list; returns entries kept, -1 on error |
| `polishPrepare(h)` / `polishReady(h)` | build Harper in the background / check it |
| `free(h)` | |

Errors come back as strings prefixed with U+0001; panics never cross FFI.

Android keeps its original model, thread count, 100 ms microphone chunks
and 600 ms partial target. A 20-chunk queue bounds the streaming backlog.
An overrun discards the utterance and asks the user to repeat it. Finger
cancellation, editor changes and model replacement invalidate older callbacks.
Android password input variations disable dictation.

The standalone host checks for editor and model replacement, and for
picking the field mode, need a local Kotlin compiler and JVM.

```bash
src=android/app/src
out=$(mktemp -d)
kotlinc "$src/main/java/com/kotoba/ime/DictationGate.kt" \
  "$src/main/java/com/kotoba/ime/WritingMode.kt" \
  "$src/test/java/com/kotoba/ime/DictationGateTest.kt" \
  "$src/test/java/com/kotoba/ime/WritingModeTest.kt" -d "$out"
kotlin -classpath "$out" com.kotoba.ime.DictationGateTestKt
kotlin -classpath "$out" com.kotoba.ime.WritingModeTestKt
```

## macOS streaming

Build with `cargo build --locked --release -p kotoba-core`. The library is
`target/release/libkotoba_core.dylib`. Run
`cargo test --locked --release -p kotoba-core` with the model files, local
runtime and WAV fixtures in place. The library and its text-pass tests also
build on Linux. See [kotoba.h](kotoba-core/include/kotoba.h)
for the complete ABI. Calls on a single handle must be serialized.

1. Call `kotoba_set_ort_dylib` before loading the first model. Pass the
   streaming model directory, Silero path and thread count to `kotoba_load`.
2. Resolve all five stream functions together. For older libraries or a
   model without streaming support, use `kotoba_transcribe` after capture.
3. Call `kotoba_stream_begin` with a partial interval in the range
   80–2,000 ms and keep its nonzero token. A fresh token is required for
   each utterance. A stale token cannot end or cancel another utterance.
4. Push 16 kHz mono Float32 PCM with `kotoba_stream_push`. The desktop
   limits are two seconds per push and 60 seconds per utterance.
   Under load, disable partial decoding while still feeding all PCM.
   Partials are revisable and can arrive less often than the target interval.
5. Finish once with `kotoba_stream_end` or discard with `kotoba_stream_cancel`.
   A failed push on the current token also aborts its stream. Free every
   returned string, including errors and empty finals, with `kotoba_string_free`.
   Release the model with `kotoba_free` after its last call.
6. Optional: pass the final text through `kotoba_refine` (the
   [text pass](#text-pass)) with the `KOTOBA_REFINE_*` flags. Load the word
   list once with `kotoba_set_dictionary`. For Harper, call
   `kotoba_polish_prepare` and wait for `kotoba_polish_ready`.

The macOS Moonshine streaming loader uses sequential graph execution in
each of its five ONNX sessions. It preserves the requested intra-op thread
count. This change is local to macOS.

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

## Text pass

Runs once on the final transcript, in this order. Each step has a switch on
the setup screen. Tests: `cargo test --release -p kotoba-core --lib -- dict:: refine::`
(no models needed).

| step | example | notes |
|---|---|---|
| fillers | "Um, I think so." → "I think so." | um, umm, uh, uhh, uhm, erm. "Uh oh" and "uh-huh" stay |
| dictionary | "black well" → "Blackwell" | your word list, see below |
| "scratch that" | "Send it to John. Scratch that. Send it to Mary." → "Send it to Mary." | said alone, it removes the previous dictation |
| Harper | "an test" → "a test" | see [Grammar polish](#grammar-polish-harper) |
| "new line", "new paragraph" | "Hi John. New line. How are you?" → two lines | multi-line fields only |
| field mode | "Best pizza near me." → "Best pizza near me" | no final period in search boxes, address bars, name and subject fields, and chat apps |

Spoken commands only fire where they cannot be ordinary speech: as a clause
of their own, or as the last words of the utterance. "Start a new line of
products" and "scratch that itch" stay text.

**Dictionary.** Setup screen → Dictionary. One entry per line:

```text
black well => Blackwell     replacement: whole words, any casing
Kotoba                      term: always spelled and cased like this
# comment
```

It is stored in the app's private files (`dictionary.txt`), at most 2,000
entries. Matching is on word boundaries, the longest entry wins, and the
output of one entry is never fed to another.

**Undo.** The key at the bottom right removes the last dictation. It only
deletes when that text is still right before the cursor.

**Field mode.** `WritingMode.kt` reads the field's input type, IME action and
app package. Chat is a short-message field, a send action, or a known chat
app (the list is in that file).

Cost: the rules (everything except Harper) took 46 µs per call on an x86
desktop with a 2,000-entry dictionary and a 33-word utterance. Not yet
measured on the tablet.

## Grammar polish (Harper)

Final transcripts go through [Harper](https://github.com/Automattic/harper)
(`harper-core` 2.0.0; 3.x needs a newer rustc than 1.92), fully offline:

- Auto-applies only fixes for dictation mistakes: a/an, lowercase "i",
  repeated words, their/they're, "could of", comma spacing. Spelling, style
  (e.g. Oxford comma) and rewording lints are never applied, so names and
  your phrasing stay as spoken.
- Context-aware casing: dictating after "Buy milk and " turns Moonshine's
  "The …" into "the …", but keeps "I", "Friday", "John", "NASA".
- Toggle on the setup screen ("Fix grammar & casing offline"), on by default.

Cost on the tablet:

| | |
|---|---|
| polish per sentence | 17–30 ms (≈125 ms the first time) |
| build at startup | ~5–6 s on one background thread at nice 10; dictation works meanwhile, unpolished |
| memory | **+~110 MB PSS** (288 MB vs 177 MB). Harper's curated dictionary is a process-wide static and is never freed; turning polish off before the keyboard starts skips it entirely |
| `libkotoba_core.so` | 1.4 MB → 7.6 MB |

No false fixes on the six benchmark sentences (all left unchanged).

## Debugging

- `adb logcat -s kotoba` reports model and timing information including
  `audio`, `infer_after_release`, `polish` (now the whole text pass) and
  `release_to_text`. The IME no longer logs raw or polished transcripts,
  and never logs dictionary entries.
- Debug WAV capture is off by default. Only use it with explicit consent
  and disposable, non-sensitive speech. A developer can create a `debug`
  flag in `/sdcard/Android/data/com.kotoba.ime/files/` to enable it.
  The keyboard displays a recording indicator and writes raw audio to
  `last.wav` in that folder. Remove the flag before the next utterance
  to disable saving. Delete `last.wav` separately to remove the local audio.

## License

MIT, see [LICENSE](LICENSE). The vendored transcribe-rs, the models and the
other dependencies keep their own licenses: see [THIRD_PARTY.md](THIRD_PARTY.md).
