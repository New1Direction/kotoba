# Kotoba

An offline English voice keyboard for Android 10 and later. Hold the mic to
dictate or use Tap mode to start and stop. Moonshine Tiny runs on the device.
The keyboard requests microphone access only. Its models are bundled in the
APK, and it has no internet permission.

**0.2.0 beta 2** targets 32-bit ARM and ARM64. The original ZTE K87CA
(Android 10, 4 × Cortex-A53 at 1.3 GHz, 2 GB RAM) remains the reference device.
Beta 2 keeps the same speech models and makes grammar edits optional. See the
[beta checklist](docs/BETA.md) for what still needs hardware verification.

## Start dictating

1. Install the beta APK and open **Kotoba Beta**. Allow microphone access.
2. Enable **Kotoba Beta voice** in Android keyboard settings, return to the app
   and choose it. The keyboard icon beside the mic switches back.
3. Tap the practice field. Hold the mic, say a sentence and release. In **Tap
   mode**, tap once to start and again to finish. Cancel discards the recording.
   The timer stops capture after 30 seconds in Tap mode or 60 seconds in Hold
   mode. Use shorter phrases on slow devices.
4. Turn **Review** on to keep previews inside the keyboard. Compare the cleaned
   version with the original speech transcript, then insert or discard. The
   original bypasses cleanup and undo commands. Selecting text also turns on
   review for that dictation. Use **Trim** to tap unwanted words and cross them
   out. Tap again to restore them, or **Reset** to discard all cuts. Switching
   between original and cleaned text resets the cuts. Trim works on up to
   200 words and 4,096 UTF-16 code units. Reviews clear on field changes.
5. Say “New bullet. Buy milk. New bullet. Call Sam.” in a multiline field.
   Pause before and after each command. For punctuation try “Ready. Insert
   question mark.” See the [command list](#text-pass).

Tap the style in the top row to switch output.

| Style | What happens |
| --- | --- |
| Format (default) | Apply your dictionary, spoken commands and field punctuation. Skip automatic grammar changes and filler removal. |
| Original | Keep the recognizer's words. Commands remain literal and the dictionary is bypassed. |
| Polish | Offer grammar and filler edits. Review changes before anything reaches the editor. |

A spoken command to remove a previous dictation always needs confirmation.
The keyboard keeps no transcript history. With Review off, Format and Original
can show live composing text in the receiving app. An app can keep text it has
already received. Turn on Review before dictating sensitive material. The
dictionary stays in private app files unless you export it. Android password
fields disable dictation.

For a local check, open **Tablet check** in setup, select the streaming
model and tap **Run tablet check**. This works before granting microphone
access. The [test instructions](docs/BETA.md) explain the comparison.

The Kotlin input method handles recording, review and editor integration.
The Rust engine uses Moonshine via [transcribe-rs](https://github.com/cjpais/transcribe-rs)
on ONNX Runtime, Silero speech detection, automatic gain control and a
[local text pass](#text-pass).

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
scripts/build.sh    cargo-ndk + Gradle, APK verification and optional install
```

## Build

Use JDK 17, Android SDK platform and build-tools 34, NDK 26.3.11579264,
Rust (tested with 1.92), cargo-ndk, curl, tar, unzip, shasum and Python 3.
Set `JAVA_HOME` and `ANDROID_HOME`. Override `ANDROID_NDK_HOME` if necessary.
The first build downloads shared model files and runtimes. The model exports
and Android runtime are checked against [assets.sha256](scripts/assets.sha256).

```bash
rustup target add armv7-linux-androideabi aarch64-linux-android
cargo install cargo-ndk --locked
scripts/build.sh --beta
# android/app/build/outputs/apk/beta/app-beta.apk
```

- `scripts/build.sh --beta --install` installs a **separate** test package
  (`com.kotoba.ime.beta`) and launches setup. It never sets the default IME.
- `scripts/build.sh --install` retains the original personal workflow, including
  the microphone grant and setting the IME. This package is `com.kotoba.ime`.
  It enables the [developer tools](#debugging).
- Set `ABI=arm64-v8a` or `ABI=armeabi-v7a` for a single architecture.
  Both are included by default. Only the selected model is extracted on first
  use. Model switching may require additional free space.
- Personal and beta packages use the local debug signing key. They are for
  private testing. Upgrades require the same key. A different key requires
  uninstalling the previous test package, which clears its dictionary.
  Export your words first.
- `scripts/build.sh --release` builds an unsigned APK with both ARM targets.
  [Sign and verify the release](docs/BETA.md#owner-signing) separately.
  Production upgrades require a consistent owner key. Keep it outside Git.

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

Run `scripts/test-kotlin.sh` with Kotlin 2.0.21 and JDK 17 for host checks
covering input ownership, field and password rules, transcript review,
capture limits, whitespace and dictionary imports. Run `scripts/check-apk.sh PATH_TO_BETA_APK`
for a standalone package check. The build runs it automatically.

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

These are historical measurements from before the beta.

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

Runs once on the final transcript in Format and Polish. The table lists
all available rules in execution order. Fillers and Harper are Polish-only. The spoken commands
switch controls undo, line breaks, bullets and punctuation. Tests: `cargo test --release -p kotoba-core --lib -- dict:: refine::`
(no models needed).

| step | example | notes |
|---|---|---|
| fillers | "Um, I think so." → "I think so." | um, umm, uh, uhh, uhm, erm. "Uh oh" and "uh-huh" stay |
| dictionary | "black well" → "Blackwell" | your word list, see below |
| "scratch that" | "Send it to John. Scratch that. Send it to Mary." → "Send it to Mary." | said alone, it asks to remove the previous dictation |
| Harper | "an test" → "a test" | see [Grammar polish](#grammar-polish-harper) |
| field mode | "Best pizza near me." → "Best pizza near me" | no final period in search boxes, address bars, name and subject fields, and chat apps |
| "new line", "new paragraph" | "Hi John. New line. How are you?" → two lines | multi-line fields only |
| "new bullet" | "New bullet. milk." → "• Milk." | multi-line fields only |
| "insert question mark" | "Ready. Insert question mark." → "Ready?" | also comma, period, colon, semicolon and exclamation mark |


Formatting commands require a separate clause. "Scratch that" and line
breaks may also appear at the end of an utterance. Pause between commands.
The recogniser can miss a clause boundary. Review lets you use the original. "Start a new line of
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

**Backup.** Export saved dictionary writes a plain UTF-8 file to the
location you select. Import opens a preview in the editor after confirmation.
Tap Save dictionary to apply it. Limits are 2 MiB, 2,000 entries and 200
characters per entry. Protect exported files if they include names or private terms.

**Undo.** The key at the bottom right removes the last dictation. It only
deletes when that text is still right before the cursor.

**Field mode.** `WritingMode.kt` reads the field's input type, IME action and
app package. Chat is a short-message field, a send action, or a known chat
app (the list is in that file).

Cost: the rules (everything except Harper) took 46 µs per call on an x86
desktop with a 2,000-entry dictionary and a 33-word utterance. Not yet
measured on the tablet.

## Grammar polish (Harper)

In Polish mode, final transcripts can go through [Harper](https://github.com/Automattic/harper)
(`harper-core` 2.0.0; 3.x needs a newer rustc than 1.92), fully offline:

- Suggests fixes for common dictation mistakes including a/an, lowercase "i",
  repeated words, their/they're, "could of", comma spacing. Spelling, style
  (e.g. Oxford comma) and rewording lints are excluded. Review the suggested words before accepting.
- Context-aware casing: dictating after "Buy milk and " turns Moonshine's
  "The …" into "the …", but keeps "I", "Friday", "John", "NASA".
- Enable “Fix grammar and casing offline” under Polish options. Starting in
  Format or Original skips the grammar load. After it loads, switching back
  leaves its cache in memory until the process exits.

Cost on the tablet:

| | |
|---|---|
| polish per sentence | 17–30 ms (≈125 ms the first time) |
| build at startup | ~5–6 s on one background thread at nice 10; dictation works meanwhile, unpolished |
| memory | **+~110 MB PSS** (288 MB vs 177 MB). Harper's curated dictionary is a process-wide static and is never freed; turning polish off before the keyboard starts skips it entirely |
| `libkotoba_core.so` | 1.4 MB → 7.6 MB |

No false fixes on the six benchmark sentences (all left unchanged).

## Debugging

Raw WAV capture and the ADB benchmark are restricted to the personal build.
Beta and unsigned production builds ignore both triggers. For benchmark
details see [the beta checklist](docs/BETA.md).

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
