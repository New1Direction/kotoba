//! JNI exports for `com.kotoba.ime.KotobaNative`.
//!
//! Contract (see KotobaNative.kt):
//! * `init(modelDir, vadPath, ortLibPath, threads, accel): Long` -> handle, or 0 on failure
//!   (then `lastError()` has the reason).
//! * `transcribe(h, pcm16k): String`, `streamEnd(h): String` -> text, or an
//!   error string starting with ERR_PREFIX (U+0001).
//! * `streamPush(h, pcm16k, allowPartial): String?` -> new partial text, null if unchanged,
//!   or an ERR_PREFIX string.
//! * `polish(h, text, beforeCursor): String` -> Harper-polished text.
//! * `setDictionary(h, text): Int` -> entries kept, or -1.
//! * `refine(h, text, beforeCursor, flags): String` -> the whole text pass
//!   (see `refine`). A leading UNDO_PREFIX (U+0002) means: remove the
//!   previous dictation first, then type the rest.
//! * `free(h)`.
//!
//! No panic ever crosses the FFI boundary: every entry point runs inside
//! `catch_unwind` and converts panics into error strings.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;

use jni::objects::{JClass, JFloatArray, JString};
use jni::sys::{jlong, jstring};
use jni::JNIEnv;

use crate::Kotoba;

const ERR_PREFIX: char = '\u{1}';
/// First char of a `refine` result that asks the IME to undo the last commit.
const UNDO_PREFIX: char = '\u{2}';

static LAST_ERROR: Mutex<String> = Mutex::new(String::new());

fn set_last_error(e: String) {
    log::error!("kotoba: {e}");
    *LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()) = e;
}

fn panic_msg(p: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        format!("panic: {s}")
    } else if let Some(s) = p.downcast_ref::<String>() {
        format!("panic: {s}")
    } else {
        "panic: <non-string payload>".into()
    }
}

/// Run `f`, mapping both `Err` and panics to `Err(String)`.
fn guard<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => Err(panic_msg(p)),
    }
}

fn init_logging() {
    #[cfg(target_os = "android")]
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("kotoba")
            .with_filter(
                android_logger::FilterBuilder::new()
                    .parse("info,transcribe_rs=warn,ort=warn")
                    .build(),
            ),
    );
}

fn handle<'a>(h: jlong) -> Result<&'a Mutex<Kotoba>, String> {
    if h == 0 {
        return Err("null handle".into());
    }
    // SAFETY: h was produced by Box::into_raw in `init` and is only freed by `free`.
    Ok(unsafe { &*(h as *const Mutex<Kotoba>) })
}

fn with<T>(h: jlong, f: impl FnOnce(&mut Kotoba) -> Result<T, String>) -> Result<T, String> {
    let m = handle(h)?;
    let mut k = m.lock().unwrap_or_else(|p| p.into_inner());
    f(&mut k)
}

fn get_string(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s)
        .map(|j| j.into())
        .map_err(|e| format!("bad string arg: {e}"))
}

fn get_floats(env: &mut JNIEnv, a: &JFloatArray) -> Result<Vec<f32>, String> {
    let n = env.get_array_length(a).map_err(|e| format!("array len: {e}"))? as usize;
    let mut v = vec![0f32; n];
    env.get_float_array_region(a, 0, &mut v)
        .map_err(|e| format!("array read: {e}"))?;
    Ok(v)
}

fn to_jstring(env: &mut JNIEnv, s: &str) -> jstring {
    match env.new_string(s) {
        Ok(j) => j.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn result_string(env: &mut JNIEnv, r: Result<String, String>) -> jstring {
    match r {
        Ok(s) => to_jstring(env, &s),
        Err(e) => {
            set_last_error(e.clone());
            to_jstring(env, &format!("{ERR_PREFIX}{e}"))
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_init(
    mut env: JNIEnv,
    _c: JClass,
    model_dir: JString,
    vad_path: JString,
    ort_lib: JString,
    threads: jni::sys::jint,
    accel: JString,
) -> jlong {
    let r = guard(|| {
        init_logging();
        let model_dir = get_string(&mut env, &model_dir)?;
        let vad_path = get_string(&mut env, &vad_path)?;
        let ort_lib = get_string(&mut env, &ort_lib)?;
        crate::set_ort_dylib(&ort_lib)?;
        let accel = get_string(&mut env, &accel)?;
        let k = Kotoba::load(
            Path::new(&model_dir),
            Path::new(&vad_path),
            threads.max(0) as usize,
            &accel,
        )?;
        Ok(Box::into_raw(Box::new(Mutex::new(k))) as jlong)
    });
    match r {
        Ok(h) => h,
        Err(e) => {
            set_last_error(e);
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_lastError(
    mut env: JNIEnv,
    _c: JClass,
) -> jstring {
    let e = LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()).clone();
    to_jstring(&mut env, &e)
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_isStreaming(
    _env: JNIEnv,
    _c: JClass,
    h: jlong,
) -> jni::sys::jboolean {
    guard(|| with(h, |k| Ok(k.is_streaming()))).unwrap_or(false) as jni::sys::jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_transcribe(
    mut env: JNIEnv,
    _c: JClass,
    h: jlong,
    pcm: JFloatArray,
) -> jstring {
    let r = guard(|| {
        let pcm = get_floats(&mut env, &pcm)?;
        with(h, |k| k.transcribe(&pcm))
    });
    result_string(&mut env, r)
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_streamBegin(
    mut env: JNIEnv,
    _c: JClass,
    h: jlong,
) -> jstring {
    let r = guard(|| with(h, |k| k.stream_begin().map(|_| String::new())));
    result_string(&mut env, r)
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_streamPush(
    mut env: JNIEnv,
    _c: JClass,
    h: jlong,
    pcm: JFloatArray,
    allow_partial: jni::sys::jboolean,
) -> jstring {
    let r = guard(|| {
        let pcm = get_floats(&mut env, &pcm)?;
        with(h, |k| k.stream_push(&pcm, allow_partial != 0))
    });
    match r {
        Ok(None) => std::ptr::null_mut(),
        Ok(Some(s)) => to_jstring(&mut env, &s),
        Err(e) => result_string(&mut env, Err(e)),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_streamEnd(
    mut env: JNIEnv,
    _c: JClass,
    h: jlong,
) -> jstring {
    let r = guard(|| with(h, |k| k.stream_end()));
    result_string(&mut env, r)
}

/// Harper polish of a final transcript; `before` = text before the cursor.
#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_polish(
    mut env: JNIEnv,
    _c: JClass,
    h: jlong,
    text: JString,
    before: JString,
) -> jstring {
    let r = guard(|| {
        let text = get_string(&mut env, &text)?;
        let before = get_string(&mut env, &before)?;
        with(h, |k| Ok(k.polish(&text, &before)))
    });
    result_string(&mut env, r)
}

/// Replace the personal dictionary. Returns the entries kept, -1 on error.
#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_setDictionary(
    mut env: JNIEnv,
    _c: JClass,
    h: jlong,
    text: JString,
) -> jni::sys::jint {
    let r = guard(|| {
        let text = get_string(&mut env, &text)?;
        with(h, |k| Ok(k.set_dictionary(&text)))
    });
    match r {
        Ok(n) => n as jni::sys::jint,
        Err(e) => {
            set_last_error(e);
            -1
        }
    }
}

/// Full text pass over a final transcript; `before` = text before the cursor.
#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_refine(
    mut env: JNIEnv,
    _c: JClass,
    h: jlong,
    text: JString,
    before: JString,
    flags: jni::sys::jint,
) -> jstring {
    let r = guard(|| {
        let text = get_string(&mut env, &text)?;
        let before = get_string(&mut env, &before)?;
        with(h, |k| Ok(encode_refined(k.refine(&text, &before, flags as u32))))
    });
    result_string(&mut env, r)
}

fn encode_refined(r: crate::refine::Refined) -> String {
    if r.undo_previous {
        format!("{UNDO_PREFIX}{}", r.text)
    } else {
        r.text
    }
}

/// Start building Harper in the background (call when polish is enabled).
#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_polishPrepare(
    _env: JNIEnv,
    _c: JClass,
    h: jlong,
) {
    let _ = guard(|| with(h, |k| {
        k.polish_prepare();
        Ok(())
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_polishReady(
    _env: JNIEnv,
    _c: JClass,
    h: jlong,
) -> jni::sys::jboolean {
    guard(|| with(h, |k| Ok(k.polish_ready()))).unwrap_or(false) as jni::sys::jboolean
}

/// "audioMs,speechMs,vadMs,inferMs" for the last finished utterance.
#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_lastTiming(
    mut env: JNIEnv,
    _c: JClass,
) -> jstring {
    let t = crate::last_timing();
    to_jstring(
        &mut env,
        &format!("{},{},{},{}", t.audio_ms, t.speech_ms, t.vad_ms, t.infer_ms),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_kotoba_ime_KotobaNative_free(
    _env: JNIEnv,
    _c: JClass,
    h: jlong,
) {
    if h == 0 {
        return;
    }
    let _ = catch_unwind(|| {
        // SAFETY: produced by Box::into_raw in `init`; Kotlin nulls its copy.
        drop(unsafe { Box::from_raw(h as *mut Mutex<Kotoba>) });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_turns_panics_into_errors() {
        let r: Result<(), String> = guard(|| panic!("boom"));
        assert_eq!(r.unwrap_err(), "panic: boom");
        let r: Result<u8, String> = guard(|| Err("bad".into()));
        assert_eq!(r.unwrap_err(), "bad");
    }

    #[test]
    fn undo_is_a_prefix_not_a_transcript() {
        use crate::refine::Refined;
        let plain = Refined { text: "hello".into(), undo_previous: false };
        assert_eq!(encode_refined(plain), "hello");
        let undo = Refined { text: "hello".into(), undo_previous: true };
        assert_eq!(encode_refined(undo), "\u{2}hello");
        let only = Refined { text: String::new(), undo_previous: true };
        assert_eq!(encode_refined(only), "\u{2}");
    }

    #[test]
    fn null_handle_is_an_error_not_ub() {
        assert!(with(0, |_| Ok(())).is_err());
    }
}
