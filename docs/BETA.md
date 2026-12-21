# Android 0.2 beta checks

The test build uses `com.kotoba.ime.beta` and the local debug signing key.
Keep it separate from production. The APK bundles both English models. On
first use, the app extracts only the selected one and Silero. Allow room for
the APK, Android's native libraries and both models if you plan to switch.

## Before installing

Run from the repository root. The Kotlin host checks need a compiler on PATH.
Linux users should set ORT_DYLIB_PATH to their x86-64 ONNX Runtime shared
library. On macOS set it to the arm64 dylib under third_party after fetching.
The model tests were run with host runtime 1.24.1 and the APK uses 1.32.0.

```bash
scripts/fetch.sh
cargo test --locked --release -p kotoba-core
scripts/test-kotlin.sh
scripts/test-speech.sh
scripts/build.sh --beta
(cd android && ./gradlew :app:lintBeta)
```

The last build step validates the signature, alignment, package ID, permissions,
native architectures, ARM64 segment alignment, notices and model hashes.
The JVM smoke test sends fixture audio through the actual Kotlin JNI bridge,
then checks dictionary replacement, raw and cleaned review, undo and formatting.
It does not exercise Android microphone capture or editor callbacks.

## Results for this beta

The Linux x86-64 host passed 32 Rust unit tests, 7 model-backed integration
tests, 4 Kotlin host programs and the Kotlin/JNI speech test. Both APKs
built and passed package verification. Android beta lint reported zero
errors and five warnings about ChromeOS x86-64 support, possible redundant
background drawing and three English strings. A clean checkout with only
the patch also passed Kotlin compilation and Android beta lint.
The Android capture, keyboard lifecycle, latency and memory checks below
remain unverified on physical hardware.

| LibriSpeech sample | Clips | Speakers | Words | Raw errors | Cleaned errors | Raw WER | Cleaned WER |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| test-clean | 100 | 36 | 2,084 | 103 | 107 | 4.94% | 5.13% |
| test-other | 100 | 28 | 1,645 | 248 | 262 | 15.08% | 15.93% |

The text pass added four word errors on test-clean and fourteen on
test-other in aggregate. Neither set triggered an undo. A word-for-word
score penalizes intentional rewrites and does not measure punctuation or
readability. These samples do not isolate which cleanup rules caused the
changes. For exact wording, turn on Review and select the original transcript
when the cleaned result changes the intended meaning. Before enabling more
automatic edits, compare each rule independently and test conversational
speech and commands on devices. See the scoring procedure below.

## Hardware checks still required

Repeat on the reference 32-bit tablet and an ARM64 phone. Record the device,
OS, APK digest and outcomes. Use disposable text in the test fields.

| Scenario | Expected outcome |
| --- | --- |
| Airplane mode, clean install | Setup works without downloads, the microphone can be denied and later granted, and choosing the keyboard returns to the practice field. |
| Hold and Tap | Capture starts only on request, stops on release or second tap, and stops at the time limit. Cancel and hiding the keyboard close the mic. |
| Review | No composing text reaches the field before approval. Original inserts literal commands. Discard leaves the field unchanged. |
| Changing apps, rotating or switching keyboards | Pending reviews and late recognition callbacks cannot write into another field. |
| Undo and selection | Undo requires the last insertion immediately before the cursor. Existing selected text survives a cancelled review. |
| Text and numeric passwords | The mic stays off and the field stays unchanged. |
| Search, notes and chat | Compare automatic endings, explicit punctuation and multiline bullets. Verify spoken commands can be disabled. |
| Dictionary | Export, import, discard the preview and restart. Repeat with Save and check the restored spelling. A malformed file must leave saved words intact. |
| Device stress | Switch models, repeat 100 short utterances, try long speech, silence, background sound and limited storage. Check for dropped words, accidental commands, memory growth, crashes and unresponsive UI. |
| Accessibility | With TalkBack, check the start, stop, review and discard actions. Check portrait, landscape and large font sizes. |

## Timing on Android

Use the personal build for measurements. Put consented 16 kHz mono PCM16 WAV
fixtures in the app's external files/bench directory. Keep microphone tests
separate from direct audio replay.

```bash
adb shell am start -n com.kotoba.ime/.SetupActivity --ez bench true
adb logcat -s kotoba
```

Replay includes a warm-up, uses the selected model's default threads unless
overridden, and runs the same text pass as the multiline practice field.
The summary reports count, median, nearest-rank p95 and maximum milliseconds
from the simulated release to the cleaned result. UI rendering, review time
and the receiving app's insertion delay are outside this measurement. Log the
complete settings alongside results. Compare matched clips on the same
hardware and inspect errors as well as latency.

## Speech quality on the host

Download and unpack the [LibriSpeech test sets](https://www.openslr.org/12/)
by Vassil Panayotov and collaborators (CC BY 4.0). Set ORT_DYLIB_PATH as
above and install ffmpeg. With no explicit count each run uses the 100
clip IDs with the smallest SHA-256 digests, selected before recognition.

```bash
cargo build --locked --release -p kotoba-core
python3 scripts/score_speech.py /path/to/LibriSpeech/test-clean
python3 scripts/score_speech.py /path/to/LibriSpeech/test-other
```

The desktop streaming API gets 100 ms blocks with a 600 ms partial target
and one inference thread. The scorer compares the raw text and final text
using all five cleanup flags, a ready Harper instance, an empty dictionary
and no previous context. It counts corpus-level word substitutions, insertions
and deletions, divided by reference words. Text is lowercased and tokenized
into English letters and digits with internal apostrophes. Punctuation and
case do not affect this metric. Clips are fed without real-time pacing.
This measures read speech. It cannot establish conversational accuracy or
the accuracy of spoken commands on a phone.
