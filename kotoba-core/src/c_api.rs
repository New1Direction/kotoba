//! C ABI for desktop hosts (a macOS app loads `libkotoba_core.dylib` with
//! dlopen). Mirrors the JNI layer: every entry point catches panics and
//! reports errors through an optional `err_out` string the caller frees with
//! `kotoba_string_free`. The handle is not thread-safe: callers serialize.

use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::ptr;

use crate::{DesktopStream, Kotoba, SAMPLE_RATE};
use std::sync::atomic::{AtomicU64, Ordering};

// IDs are process-wide, not memory addresses. A late callback from a prior
// utterance cannot accidentally address the currently open one.
static NEXT_STREAM: AtomicU64 = AtomicU64::new(1);

fn owned_string(text: String) -> *mut c_char {
    CString::new(text.replace('\0', " ")).unwrap_or_default().into_raw()
}

fn set_err(err_out: *mut *mut c_char, msg: String) {
    if err_out.is_null() {
        return;
    }
    let c = CString::new(msg.replace('\0', " ")).unwrap_or_default();
    // SAFETY: caller passed a valid, writable pointer (checked non-null above).
    unsafe { *err_out = c.into_raw() };
}

fn str_arg<'a>(p: *const c_char, name: &str) -> Result<&'a str, String> {
    if p.is_null() {
        return Err(format!("{name} is null"));
    }
    // SAFETY: caller passes a NUL-terminated string that outlives this call.
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .map_err(|_| format!("{name} is not UTF-8"))
}

fn guarded<T>(err_out: *mut *mut c_char, fail: T, f: impl FnOnce() -> Result<T, String>) -> T {
    if !err_out.is_null() {
        // SAFETY: the caller provides an empty, writable output slot.
        unsafe { *err_out = ptr::null_mut() };
    }
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            set_err(err_out, e);
            fail
        }
        Err(_) => {
            set_err(err_out, "kotoba: panic".into());
            fail
        }
    }
}

/// Point ONNX Runtime at `libonnxruntime.dylib`. Call once, before `kotoba_load`.
#[no_mangle]
pub extern "C" fn kotoba_set_ort_dylib(path: *const c_char, err_out: *mut *mut c_char) -> bool {
    guarded(err_out, false, || {
        crate::set_ort_dylib(str_arg(path, "path")?)?;
        Ok(true)
    })
}

/// Load a Moonshine model directory and the Silero VAD model on the CPU.
/// Returns null on failure (see `err_out`).
#[no_mangle]
pub extern "C" fn kotoba_load(
    model_dir: *const c_char,
    vad_model: *const c_char,
    threads: u32,
    err_out: *mut *mut c_char,
) -> *mut Kotoba {
    guarded(err_out, ptr::null_mut(), || {
        let model_dir = Path::new(str_arg(model_dir, "model_dir")?);
        let vad_model = Path::new(str_arg(vad_model, "vad_model")?);
        let k = Kotoba::load(model_dir, vad_model, threads as usize, "cpu")?;
        Ok(Box::into_raw(Box::new(k)))
    })
}

/// Transcribe one utterance of 16 kHz mono f32 PCM. Returns a UTF-8 string
/// (possibly empty) to free with `kotoba_string_free`, or null on failure.
#[no_mangle]
pub extern "C" fn kotoba_transcribe(
    handle: *mut Kotoba,
    pcm: *const f32,
    len: usize,
    err_out: *mut *mut c_char,
) -> *mut c_char {
    guarded(err_out, ptr::null_mut(), || {
        if handle.is_null() {
            return Err("handle is null".into());
        }
        if len > isize::MAX as usize / std::mem::size_of::<f32>() {
            return Err("PCM length overflows address space".into());
        }
        let samples: &[f32] = if len == 0 {
            &[]
        } else if pcm.is_null() {
            return Err("pcm is null".into());
        } else {
            // SAFETY: caller passes `len` readable f32 samples.
            unsafe { std::slice::from_raw_parts(pcm, len) }
        };
        // SAFETY: handle came from kotoba_load and is used by one thread at a time.
        let k = unsafe { &mut *handle };
        if k.stream.is_some() {
            return Err("one-shot transcription during an active stream".into());
        }
        if samples.iter().any(|s| !s.is_finite()) {
            return Err("non-finite PCM".into());
        }
        let text = k.transcribe(samples)?;
        Ok(owned_string(text))
    })
}

/// Free a string returned by this library (results and error messages).
#[no_mangle]
pub extern "C" fn kotoba_string_free(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: `s` came from CString::into_raw in this library.
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Free a handle returned by `kotoba_load`.
#[no_mangle]
pub extern "C" fn kotoba_free(handle: *mut Kotoba) {
    if !handle.is_null() {
        // SAFETY: `handle` came from Box::into_raw in kotoba_load.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(handle) })));
    }
}

// MARK: text pass (see include/kotoba.h)

/// Replace the personal dictionary. Returns the number of entries kept, or
/// -1 on failure. A null or empty text clears it.
#[no_mangle]
pub extern "C" fn kotoba_set_dictionary(
    handle: *mut Kotoba,
    text: *const c_char,
    err_out: *mut *mut c_char,
) -> i32 {
    guarded(err_out, -1, || {
        // SAFETY: null or a live handle from kotoba_load, used serially.
        let k = unsafe { handle.as_mut() }.ok_or("handle is null")?;
        let text = if text.is_null() { "" } else { str_arg(text, "text")? };
        Ok(k.set_dictionary(text).min(i32::MAX as usize) as i32)
    })
}

/// Start building Harper in the background. Needed once before
/// `KOTOBA_REFINE_POLISH` has any effect; costs memory (see README).
#[no_mangle]
pub extern "C" fn kotoba_polish_prepare(handle: *mut Kotoba) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: null or a live handle from kotoba_load, used serially.
        if let Some(k) = unsafe { handle.as_mut() } {
            k.polish_prepare();
        }
    }));
}

/// True once Harper is built.
#[no_mangle]
pub extern "C" fn kotoba_polish_ready(handle: *mut Kotoba) -> bool {
    guarded(ptr::null_mut(), false, || {
        // SAFETY: null or a live handle from kotoba_load, used serially.
        Ok(unsafe { handle.as_ref() }.is_some_and(Kotoba::polish_ready))
    })
}

/// Run the text pass over a final transcript. `before_cursor` may be null.
/// `undo_previous` (optional) is set when the user said "scratch that" with
/// nothing before it: remove the previous dictation, then type the result.
/// Returns an owned string (possibly empty), or null on failure.
#[no_mangle]
pub extern "C" fn kotoba_refine(
    handle: *mut Kotoba,
    text: *const c_char,
    before_cursor: *const c_char,
    flags: u32,
    undo_previous: *mut bool,
    err_out: *mut *mut c_char,
) -> *mut c_char {
    guarded(err_out, ptr::null_mut(), || {
        if !undo_previous.is_null() {
            // SAFETY: writable output slot per the C contract.
            unsafe { *undo_previous = false };
        }
        // SAFETY: null or a live handle from kotoba_load, used serially.
        let k = unsafe { handle.as_ref() }.ok_or("handle is null")?;
        let text = str_arg(text, "text")?;
        let before = if before_cursor.is_null() { "" } else { str_arg(before_cursor, "before_cursor")? };
        let r = k.refine(text, before, flags);
        if !undo_previous.is_null() {
            // SAFETY: as above.
            unsafe { *undo_previous = r.undo_previous };
        }
        Ok(owned_string(r.text))
    })
}

// MARK: desktop streaming (see include/kotoba.h)

/// False for batch models. All calls on a given handle must be serialized.
#[no_mangle]
pub extern "C" fn kotoba_stream_supported(handle: *mut Kotoba) -> bool {
    guarded(ptr::null_mut(), false, || {
        // SAFETY: null or a live handle from kotoba_load, used serially.
        Ok(unsafe { handle.as_ref() }.is_some_and(Kotoba::is_streaming))
    })
}

/// Open one utterance, returning a nonzero ID on success. A second begin
/// while active is rejected without disturbing the original stream.
#[no_mangle]
pub extern "C" fn kotoba_stream_begin(
    handle: *mut Kotoba,
    interval_ms: u32,
    err_out: *mut *mut c_char,
) -> u64 {
    guarded(err_out, 0, || {
        // SAFETY: null or a live handle from kotoba_load, used serially.
        let k = unsafe { handle.as_mut() }.ok_or("handle is null")?;
        if k.stream.is_some() {
            return Err("stream already active".into());
        }
        if !(80..=2_000).contains(&interval_ms) {
            return Err("partial interval must be 80..2000 ms".into());
        }
        let id = NEXT_STREAM
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| "stream IDs exhausted")?;
        let interval_samples = interval_ms as usize * SAMPLE_RATE / 1_000;
        k.stream_begin()?;
        k.stream.as_mut().ok_or("stream initialization failed")?.desktop = Some(DesktopStream {
            id,
            interval_samples,
            next_partial: interval_samples,
        });
        Ok(id)
    })
}

/// A stale call cannot change any state. An error on a matched operation
/// discards that utterance, so a partial command can never become a final.
fn with_stream<T>(
    handle: *mut Kotoba,
    id: u64,
    f: impl FnOnce(&mut Kotoba) -> Result<T, String>,
) -> Result<T, String> {
    // SAFETY: null or a live handle from kotoba_load, used serially.
    let k = unsafe { handle.as_mut() }.ok_or("handle is null")?;
    let active = k.stream.as_ref().and_then(|s| s.desktop.as_ref()).map(|d| d.id);
    if active != Some(id) {
        return Err("inactive or stale stream ID".into());
    }
    let result = catch_unwind(AssertUnwindSafe(|| f(k)))
        .unwrap_or_else(|_| Err("kotoba stream panicked".into()));
    if result.is_err() {
        k.stream = None;
    }
    result
}

/// Process the next 16 kHz mono block. A successful push with no changed
/// partial returns true and a null partial. No caller buffer is retained.
#[no_mangle]
pub extern "C" fn kotoba_stream_push(
    handle: *mut Kotoba,
    id: u64,
    pcm: *const f32,
    len: usize,
    allow_partial: bool,
    partial_out: *mut *mut c_char,
    err_out: *mut *mut c_char,
) -> bool {
    guarded(err_out, false, || {
        if !partial_out.is_null() {
            // SAFETY: writable, disjoint output slots per the C contract.
            unsafe { *partial_out = ptr::null_mut() };
        }
        with_stream(handle, id, |k| {
            let received = k.stream.as_ref().ok_or("inactive stream")?.gate.total_samples();
            if len > SAMPLE_RATE * 2 || received + len > SAMPLE_RATE * 60 {
                return Err("stream exceeds 2 s per push or 60 s total".into());
            }
            if len == 0 {
                return Ok(true);
            }
            if pcm.is_null() {
                return Err("pcm is null".into());
            }
            // SAFETY: caller supplies len initialized, readable f32 samples.
            let samples = unsafe { std::slice::from_raw_parts(pcm, len) };
            if samples.iter().any(|s| !s.is_finite()) {
                return Err("non-finite PCM".into());
            }
            if let Some(text) = k.stream_push(samples, allow_partial && !partial_out.is_null())? {
                // SAFETY: partials are disabled if there is no output slot.
                unsafe { *partial_out = owned_string(text) };
            }
            Ok(true)
        })
    })
}

/// Flush exactly once. An empty string represents silence, null an error.
#[no_mangle]
pub extern "C" fn kotoba_stream_end(
    handle: *mut Kotoba,
    id: u64,
    err_out: *mut *mut c_char,
) -> *mut c_char {
    guarded(err_out, ptr::null_mut(), || {
        with_stream(handle, id, |k| k.stream_end().map(owned_string))
    })
}

/// Discard model state without flushing or producing a final transcript.
#[no_mangle]
pub extern "C" fn kotoba_stream_cancel(
    handle: *mut Kotoba,
    id: u64,
    err_out: *mut *mut c_char,
) -> bool {
    guarded(err_out, false, || {
        with_stream(handle, id, |k| {
            k.stream = None;
            Ok(true)
        })
    })
}

// MARK: standalone speech detector

/// A Silero VAD with its own AGC, separate from any `Kotoba` handle, for
/// hosts that listen all the time and only transcribe what sounds like speech.
pub struct KotobaVad {
    vad: transcribe_rs::vad::SileroVad,
    agc: crate::agc::Agc,
}

/// Samples per frame `kotoba_vad_probability` takes (30 ms at 16 kHz).
#[no_mangle]
pub extern "C" fn kotoba_vad_frame_samples() -> usize {
    crate::vad::FRAME
}

/// Load the Silero VAD model on its own. Call `kotoba_set_ort_dylib` first.
/// Returns null on failure (see `err_out`).
#[no_mangle]
pub extern "C" fn kotoba_vad_load(vad_model: *const c_char, err_out: *mut *mut c_char) -> *mut KotobaVad {
    guarded(err_out, ptr::null_mut(), || {
        let path = Path::new(str_arg(vad_model, "vad_model")?);
        let vad = transcribe_rs::vad::SileroVad::new(path, crate::vad::THRESHOLD)
            .map_err(|e| format!("load VAD {}: {e}", path.display()))?;
        Ok(Box::into_raw(Box::new(KotobaVad { vad, agc: crate::agc::Agc::new() })))
    })
}

/// Speech probability (0–1) of one frame of exactly `kotoba_vad_frame_samples()`
/// 16 kHz mono f32 samples, after AGC. Frames must be fed in order: the model
/// and the AGC carry state between calls. Returns a negative number on failure.
#[no_mangle]
pub extern "C" fn kotoba_vad_probability(
    vad: *mut KotobaVad,
    pcm: *const f32,
    len: usize,
    err_out: *mut *mut c_char,
) -> f32 {
    guarded(err_out, -1.0, || {
        if vad.is_null() || pcm.is_null() {
            return Err("vad or pcm is null".into());
        }
        if len != crate::vad::FRAME {
            return Err(format!("expected {} samples, got {len}", crate::vad::FRAME));
        }
        // SAFETY: caller passes `len` readable samples and uses the handle from one thread at a time.
        let mut frame = unsafe { std::slice::from_raw_parts(pcm, len) }.to_vec();
        if frame.iter().any(|s| !s.is_finite()) {
            return Err("non-finite VAD frame".into());
        }
        let v = unsafe { &mut *vad };
        v.agc.process(&mut frame);
        v.vad.speech_probability(&frame).map_err(|e| format!("vad: {e}"))
    })
}

/// Forget the model and AGC state (after a gap in the audio).
#[no_mangle]
pub extern "C" fn kotoba_vad_reset(vad: *mut KotobaVad) {
    if vad.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        use transcribe_rs::vad::Vad;
        // SAFETY: handle came from kotoba_vad_load; one thread at a time.
        let v = unsafe { &mut *vad };
        v.vad.reset();
        v.agc = crate::agc::Agc::new();
    }));
}

/// Free a handle returned by `kotoba_vad_load`.
#[no_mangle]
pub extern "C" fn kotoba_vad_free(vad: *mut KotobaVad) {
    if !vad.is_null() {
        // SAFETY: `vad` came from Box::into_raw in kotoba_vad_load.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(vad) })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn c(path: &Path) -> CString {
        CString::new(path.to_str().unwrap()).unwrap()
    }

    fn setup() -> PathBuf {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        ONCE.call_once(|| {
            if let Some(path) = std::env::var_os("ORT_DYLIB_PATH") {
                assert!(kotoba_set_ort_dylib(c(Path::new(&path)).as_ptr(), ptr::null_mut()));
                return;
            }
            let ort = std::fs::read_dir(root.join("third_party"))
                .expect("third_party/ missing: run scripts/fetch.sh")
                .filter_map(|e| e.ok())
                .map(|e| e.path().join("lib/libonnxruntime.dylib"))
                .find(|p| p.exists())
                .expect("host libonnxruntime not found");
            assert!(kotoba_set_ort_dylib(c(&ort).as_ptr(), ptr::null_mut()));
        });
        root
    }

    fn take(p: *mut c_char) -> String {
        assert!(!p.is_null());
        // SAFETY: p was just returned by this C API.
        let s = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_owned();
        kotoba_string_free(p);
        s
    }

    #[test]
    fn desktop_stream_lifecycle_and_ownership() {
        let root = setup();
        let mut err = ptr::null_mut();
        let model = c(&root.join("models/moonshine-tiny-streaming-en"));
        let vad = c(&root.join("models/silero_vad_v4.onnx"));
        let h = kotoba_load(model.as_ptr(), vad.as_ptr(), 2, &mut err);
        assert!(err.is_null() && kotoba_stream_supported(h));
        assert_eq!(kotoba_stream_begin(h, 0, &mut err), 0);
        assert!(take(err).contains("interval"));
        err = ptr::null_mut();
        let old = kotoba_stream_begin(h, 160, &mut err);
        assert!(old != 0 && err.is_null());
        assert_eq!(kotoba_stream_begin(h, 320, ptr::null_mut()), 0);
        assert!(kotoba_transcribe(h, ptr::null(), 0, ptr::null_mut()).is_null());
        assert!(kotoba_stream_cancel(h, old, &mut err));
        let id = kotoba_stream_begin(h, 160, &mut err);
        assert_ne!(id, old);
        assert!(!kotoba_stream_cancel(h, old, ptr::null_mut()));
        assert!(kotoba_stream_end(h, old, ptr::null_mut()).is_null());
        let mut partial = ptr::null_mut();
        assert!(!kotoba_stream_push(h, old, ptr::null(), 0, true, &mut partial, &mut err));
        assert!(take(err).contains("stale"));
        err = ptr::null_mut();
        assert!(kotoba_stream_push(h, id, ptr::null(), 0, true, &mut partial, &mut err));
        assert!(partial.is_null() && err.is_null());
        let mut r = hound::WavReader::open(root.join("kotoba-core/tests/fixtures/fox.wav")).unwrap();
        let pcm: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let mut outputs = Vec::new();
        for (i, chunk) in pcm.chunks(683).enumerate() {
            assert!(kotoba_stream_push(h, id, chunk.as_ptr(), chunk.len(), i > 10, &mut partial, &mut err));
            assert!(err.is_null());
            if !partial.is_null() {
                assert!(i > 10);
                outputs.push(take(partial));
                partial = ptr::null_mut();
            }
        }
        assert!(!outputs.is_empty());
        assert!(outputs.windows(2).all(|p| p[0] != p[1]));
        let final_text = take(kotoba_stream_end(h, id, &mut err)).to_lowercase();
        assert!(final_text.contains("fox") && final_text.contains("dog"), "{final_text}");
        assert!(kotoba_stream_end(h, id, ptr::null_mut()).is_null());

        // Bad audio, oversized pushes and even a panic terminate only that stream.
        let nan = [f32::NAN];
        assert!(kotoba_transcribe(h, pcm.as_ptr(), usize::MAX, ptr::null_mut()).is_null());
        assert!(kotoba_transcribe(h, nan.as_ptr(), 1, ptr::null_mut()).is_null());
        for (data, n) in [(ptr::null(), 1), (pcm.as_ptr(), SAMPLE_RATE * 2 + 1), (nan.as_ptr(), 1)] {
            let id = kotoba_stream_begin(h, 80, &mut err);
            assert!(!kotoba_stream_push(h, id, data, n, true, &mut partial, &mut err));
            assert!(!take(err).is_empty());
            err = ptr::null_mut();
            assert!(kotoba_stream_end(h, id, ptr::null_mut()).is_null());
        }
        let id = kotoba_stream_begin(h, 80, &mut err);
        let fault = with_stream::<()>(h, id, |_| panic!("injected failure"));
        assert!(fault.unwrap_err().contains("panicked"));
        let id = kotoba_stream_begin(h, 600, &mut err);
        let silence = [0f32; 1600];
        assert!(kotoba_stream_push(h, id, silence.as_ptr(), silence.len(), true, &mut partial, &mut err));
        assert!(partial.is_null());
        assert!(take(kotoba_stream_end(h, id, &mut err)).is_empty());
        kotoba_free(h);
    }

    /// No model needed: every text-pass entry point rejects a null handle
    /// and leaves its outputs in a defined state.
    #[test]
    fn text_pass_null_handle_is_an_error() {
        let mut err: *mut c_char = ptr::null_mut();
        let text = CString::new("scratch that").unwrap();
        assert_eq!(kotoba_set_dictionary(ptr::null_mut(), text.as_ptr(), &mut err), -1);
        assert!(take(err).contains("null"));
        let mut undo = true;
        let out = kotoba_refine(ptr::null_mut(), text.as_ptr(), ptr::null(), 0, &mut undo, &mut err);
        assert!(out.is_null() && !undo);
        assert!(take(err).contains("null"));
        assert!(!kotoba_polish_ready(ptr::null_mut()));
        kotoba_polish_prepare(ptr::null_mut());
    }

    #[test]
    fn desktop_stream_needs_streaming_model() {
        assert!(!kotoba_stream_supported(ptr::null_mut()));
        assert_eq!(kotoba_stream_begin(ptr::null_mut(), 160, ptr::null_mut()), 0);
        let root = setup();
        let m = c(&root.join("models/moonshine-tiny"));
        let v = c(&root.join("models/silero_vad_v4.onnx"));
        let h = kotoba_load(m.as_ptr(), v.as_ptr(), 2, ptr::null_mut());
        assert!(!h.is_null() && !kotoba_stream_supported(h));
        assert_eq!(kotoba_stream_begin(h, 160, ptr::null_mut()), 0);
        assert!(take(kotoba_transcribe(h, ptr::null(), 0, ptr::null_mut())).is_empty());
        kotoba_free(h);
    }

    /// Feeds silence then a speech fixture through the C entry points.
    /// Needs `scripts/fetch.sh` (models + host libonnxruntime), like tests/host.rs.
    #[test]
    fn vad_c_api_hears_speech_not_silence() {
        let root = setup();
        let mut err: *mut c_char = ptr::null_mut();
        let vad = kotoba_vad_load(c(&root.join("models/silero_vad_v4.onnx")).as_ptr(), &mut err);
        assert!(!vad.is_null());
        let n = kotoba_vad_frame_samples();

        let mut r = hound::WavReader::open(root.join("kotoba-core/tests/fixtures/fox.wav")).unwrap();
        let speech: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let max_prob = |pcm: &[f32]| {
            pcm.chunks_exact(n)
                .map(|f| kotoba_vad_probability(vad, f.as_ptr(), f.len(), ptr::null_mut()))
                .fold(0f32, f32::max)
        };
        let silence = vec![0f32; n * 40];
        assert!(max_prob(&silence) < 0.2, "silence scored as speech");
        kotoba_vad_reset(vad);
        assert!(max_prob(&speech) > 0.8, "speech not detected");
        // wrong frame size is an error, not a crash
        assert!(kotoba_vad_probability(vad, speech.as_ptr(), n - 1, &mut err) < 0.0);
        assert!(!err.is_null());
        kotoba_string_free(err);
        kotoba_vad_free(vad);
    }
}
