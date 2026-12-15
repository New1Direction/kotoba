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
