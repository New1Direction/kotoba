# Android 0.2.0 beta 2 checks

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

## Tablet check

1. Start Kotoba Beta with **Live preview while speaking** selected and wait
   for setup. Run in airplane mode with other apps and power settings held
   constant. Use a fresh process with Format selected and a cool device.
2. Under **Tablet check**, leave the comparison box off and choose **Run
   tablet check**. Keep setup visible. The test reserves the idle recognizer,
   temporarily disables dictionary matching, then restores the saved dictionary.
   Cancel or leave the screen to stop. It never opens the microphone.
3. Copy the result by long-pressing it. Repeat with **Compare with beta 1
   cleanup** selected. Both reports are selectable together. This loads the
   grammar engine, which remains cached until the app process ends. Close
   the process before a new cold run.
4. Compare both profiles over at least three matched runs. Record the model,
   OS, power state, app version, recognition errors and latency. Investigate
   any increase in word errors, false speech on silence, memory or median and
   p95 release delay. A backlog over 20 blocks would exceed the live capture
   buffer. Confirm with actual microphone sessions and long dictations too.

The test uses the same recognizer and the two text configurations inside
beta 2. Beta 1 cleanup reproduces its default flags with grammar ready.
It is a controlled comparison of text processing, not a replay of two APKs.
Each run contains three repetitions of two bundled sentences (54 words in
total) and two seconds of silence. Input advances in 100 ms blocks. Delays
include inference after simulated release and text processing. With six
speech samples the nearest-rank p95 is the maximum. PSS is sampled before
and between clips. Neither UI insertion nor peak memory is measured.
Do not compare these numbers with the older six-sentence benchmark in the
README. For a full upgrade check, run matched microphone tests on both APKs.

## Owner signing

Run `scripts/build.sh --release` with the Android build toolchain. The
unsigned APK uses the production ID. The personal build uses that ID too
and cannot upgrade to a different signer. Back up the dictionary before
switching signing identities. Keep any real key out of the checkout and CI.

In a separate signing environment, supply ANDROID_HOME, KOTOBA_KEYSTORE
(absolute path), KOTOBA_ALIAS, KOTOBA_STORE_PASS, KOTOBA_KEY_PASS and
KOTOBA_CERT_SHA256 through a secret manager. Pin the SHA-256 fingerprint
from the owner's independently verified signing certificate. Run
`scripts/sign-release.sh`. It rejects the Android debug certificate and a
mismatched signer, then verifies the packaged libraries, models, replay
clips and manifest. The verified APK gets a digest in its filename.
The signing script does not publish or install anything.

## Results for this beta

The Linux x86-64 host passed 32 Rust unit tests, 7 model-backed integration
tests, six Kotlin host programs and a Kotlin/JNI speech test. Both replay
sentences were exact and silence produced no text for both cleanup settings.
The beta, emulator debug and unsigned release APKs built. Lint reported
zero errors and three warnings (ChromeOS x86-64, possible background
overdraw and a count in a string). A disposable certificate was used to
exercise release signing. A wrong certificate and Android debug key were
both rejected. No production identity was used.

The beta 2 build verified against beta 1 had the same package, signer
and 15 byte-identical native library and speech model files. The version
code moved from 2 to 3. Recheck your local APK pair with
`scripts/check-upgrade.sh OLD.apk NEW.apk`. The custom instrumentation
runner is confined to debug builds. The Android 10 emulator job uses
2 GiB of RAM and an x86-64 CPU. It checks that setup can load real models
without microphone permission and recognize both sentences and silence.
The reference ARM tablet still needs physical testing.

### Paired speech comparison

| LibriSpeech sample | Clips | Words | Raw errors | Beta 1 errors | Format errors | Beta 1 WER | Format WER |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| test-clean | 100 | 2,084 | 103 | 107 | 103 | 5.13% | 4.94% |
| test-other | 100 | 1,645 | 248 | 262 | 248 | 15.93% | 15.08% |
| test-clean, second set | 100 | 2,168 | 126 | 134 | 126 | 6.18% | 5.81% |
| test-other, second set | 100 | 1,806 | 279 | 282 | 279 | 15.61% | 15.45% |
| **Combined** | **400** | **7,703** | **756** | **785** | **756** | **10.19%** | **9.81%** |

The first two rows were used to diagnose the cleanup regression.
The next two rows use separate, previously unscored clips from offset 100.
Beta 1 added 18 errors to the original sample and 11 to the second.
Format preserved all normalized words and triggered no undo commands on
these 400 clips. The acoustic model and recognizer did not change.

### Host text processing cost

Run `python3 scripts/bench-cleanup.py /path/to/LibriSpeech` from the repo
root with the same native library and ORT_DYLIB_PATH used below. It alternates
processing order across 400 reference sentences with 2,000 synthetic
dictionary entries. On the Linux x86-64 host the Format median was 30 µs
of thread CPU time and p95 was 100 µs. With beta 1 flags those values were
3,111 µs and 11,581 µs. The process sampled 163 MiB PSS before grammar
initialization and 319 MiB after warmup. These numbers exclude microphone
capture, recognition and the editor. They cannot predict release latency
or memory savings on the tablet.

## Hardware checks still required

Repeat on the reference 32-bit tablet and an ARM64 phone. Record the device,
OS, APK digest and outcomes. Use disposable text in the test fields.

| Scenario | Expected outcome |
| --- | --- |
| Airplane mode, clean install | Setup works without downloads, the microphone can be denied and later granted, and choosing the keyboard returns to the practice field. |
| Hold and Tap | Capture starts only on request, stops on release or second tap, and stops at the time limit. Cancel and hiding the keyboard close the mic. |
| Review | No composing text reaches the field before approval. Original inserts literal commands. Discard leaves the field unchanged. |
| Trim | Cross out one of two repeated words, restore it, reset the cuts and try a multiline list. Removing every word disables Insert. |
| Styles | Format skips grammar. Original preserves literal commands. A change in Polish opens review even if Review was switched off. Spoken undo needs approval. |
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
for split in test-clean test-other; do
  for offset in 0 100; do
    python3 scripts/score_speech.py "/path/to/LibriSpeech/$split" --offset "$offset" > "$split-$offset.json"
  done
done
python3 scripts/check-regression.py test-{clean,other}-{0,100}.json
```

The desktop streaming API gets 100 ms blocks with a 600 ms partial target
and one inference thread. Each clip is decoded once. The scorer compares raw
words with Format (commands, formatting and newlines), fillers alone, grammar
alone, commands with fillers, and the beta 1 default with all flags. Harper
is ready, the dictionary is empty and there is no previous cursor context. It counts corpus-level word substitutions, insertions
and deletions, divided by reference words. Text is lowercased and tokenized
into English letters and digits with internal apostrophes. Punctuation and
case do not affect this metric. Clips are fed without real-time pacing.
This measures read speech. It cannot establish conversational accuracy or
the accuracy of spoken commands on a phone.

The regression check requires all four 100-clip samples. It rejects a raw
error increase, changed words or unintended undo. Do not apply this rule to
intentional commands or dictionary substitutions.
