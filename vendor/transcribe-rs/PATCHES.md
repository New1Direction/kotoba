# Local patches to transcribe-rs 0.3.12 (MIT, vendored from crates.io)

1. `src/onnx/moonshine/streaming.rs`: public incremental API
   `stream_start` / `stream_push` / `stream_decode` so audio is encoded while
   the user speaks and partial text can be decoded mid-utterance. Input is
   buffered so the frontend only ever sees 1280-sample chunks (a short chunk
   mid-stream corrupts its conv state: "quick brown fox" -> "quick box").
   `stream_push` takes `min_new_frames` to batch encoder calls (each call
   re-encodes a 96-frame left context).
2. `src/onnx/moonshine/model.rs`: `MoonshineModel::load_with_threads`.
3. `Cargo.toml`: `ort` pinned to 2.0.0-rc.12 with `load-dynamic` and no
   default features (no binary download; works for armv7-linux-androideabi).
4. `src/accel.rs` + `src/onnx/session.rs`: `set_xnnpack_threads` (XNNPACK
   pool size was hard-wired to all cores). `stream_flush` split out of
   `stream_decode` so callers can time flush vs decode.
5. `src/onnx/session.rs` + `src/onnx/moonshine/streaming.rs` keep the requested
   intra-op threads but use sequential graph execution for streaming on macOS.
   The previous inter-op pools ran concurrently across five separate sessions.
   Other platforms retain the original execution mode.
