# Third-party code and models

Kotoba's own source is MIT (see [LICENSE](LICENSE)). It builds on the work
below. Nothing here is relicensed.

## In this repository

| what | where | license |
|---|---|---|
| [transcribe-rs](https://github.com/cjpais/transcribe-rs) 0.3.12, with local patches | `vendor/transcribe-rs` ([PATCHES.md](vendor/transcribe-rs/PATCHES.md)) | MIT, see `vendor/transcribe-rs/LICENSE` |
| Gradle wrapper | `android/gradlew*`, `android/gradle/wrapper` | Apache-2.0 |

## Downloaded by `scripts/fetch.sh`, not stored here

| what | from | license |
|---|---|---|
| Moonshine tiny (batch), ONNX export | `onnx-community/moonshine-tiny-ONNX` on Hugging Face | MIT |
| Moonshine tiny streaming, official export | `moonshine-ai/moonshine-streaming` on Hugging Face | MIT |
| Moonshine tiny streaming (int8 build) and Silero VAD v4 | `blob.handy.computer`, the model host of the [Handy](https://github.com/cjpais/Handy) project | MIT (Moonshine by Moonshine AI, Silero VAD by the Silero Team) |
| ONNX Runtime 1.32 (Android AAR) and 1.24.1 (macOS host tests) | Maven Central, GitHub releases | MIT |

The models are packaged into the APK at build time. If you ship an APK, ship
these notices with it.

## Rust crates

Resolved versions are in `Cargo.lock`. The main ones:

| crate | license |
|---|---|
| [harper-core](https://github.com/Automattic/harper) 2.0.0 (grammar polish) | Apache-2.0 |
| [ort](https://github.com/pykeio/ort) 2.0.0-rc.12 (ONNX Runtime bindings) | MIT OR Apache-2.0 |
| [jni](https://github.com/jni-rs/jni-rs) 0.21 | MIT OR Apache-2.0 |

The rest of the lock file is MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0,
CC0 or Unlicense, with these exceptions: four crates are MPL-2.0 (`colored`,
`cssparser`, `dtoa-short`, `option-ext`), used unmodified, and `webpki-roots`
is CDLA-Permissive-2.0. To list every crate with its license:

```bash
cargo metadata --format-version 1 --locked | jq -r '.packages[] | "\(.name) \(.version) \(.license)"'
```
