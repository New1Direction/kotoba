//! C ABI for desktop hosts (Groundleap on macOS loads `libkotoba_core.dylib`
//! with dlopen). Mirrors the JNI layer: every entry point catches panics and
//! reports errors through an optional `err_out` string the caller frees with
//! `kotoba_string_free`. The handle is not thread-safe: callers serialize.

use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::ptr;

use crate::Kotoba;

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
        let text = k.transcribe(samples)?;
        Ok(CString::new(text.replace('\0', " ")).unwrap_or_default().into_raw())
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

    /// Feeds silence then a speech fixture through the C entry points.
    /// Needs `scripts/fetch.sh` (models + host libonnxruntime), like tests/host.rs.
    #[test]
    fn vad_c_api_hears_speech_not_silence() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let ort = std::fs::read_dir(root.join("third_party"))
            .expect("third_party/ missing: run scripts/fetch.sh")
            .filter_map(|e| e.ok())
            .map(|e| e.path().join("lib/libonnxruntime.dylib"))
            .find(|p| p.exists())
            .expect("host libonnxruntime not found");
        let c = |s: &Path| CString::new(s.to_str().unwrap()).unwrap();
        let mut err: *mut c_char = ptr::null_mut();
        assert!(kotoba_set_ort_dylib(c(&ort).as_ptr(), &mut err));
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
