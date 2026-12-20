//! Kotoba core: offline speech-to-text for the Kotoba Android IME.
//!
//! * Moonshine (via transcribe-rs + ONNX Runtime, loaded dynamically).
//! * Silero VAD trims leading/trailing silence before inference.
//! * Two model kinds, picked from the model directory contents:
//!   - batch     (`encoder_model*.onnx` + `decoder_model_merged*.onnx`)
//!   - streaming (`streaming_config.json` + `*.ort`): audio is encoded while it
//!     is captured and partial text can be decoded mid-utterance.
//!
//! * A rules-only text pass (`refine`) between the recogniser and the text
//!   field: fillers, personal dictionary, spoken commands, Harper, field mode.
//!
//! Everything here returns `Result<_, String>`; the JNI layer (`jni_api`)
//! turns errors and panics into strings and never unwinds into the JVM.

mod agc;
mod c_api;
pub mod dict;
mod jni_api;
pub mod polish;
pub mod refine;
mod vad;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use transcribe_rs::onnx::moonshine::{
    MoonshineModel, MoonshineParams, MoonshineVariant, StreamingModel, StreamingState,
};
use transcribe_rs::onnx::Quantization;

pub use agc::Agc;
pub use vad::{trim_silence, VadGate};

pub const SAMPLE_RATE: usize = 16_000;
pub const DEFAULT_THREADS: usize = 4;
/// Decode a partial at most this often (in seconds of newly fed audio).
const PARTIAL_EVERY_SECS: f32 = 0.6;
/// Batch encoder calls: run it once this many new frames (5 ms each) are
/// stable, i.e. ~0.4 s, instead of on every 100 ms push.
const ENCODE_MIN_FRAMES: i32 = 80;

/// Point ONNX Runtime at a specific `libonnxruntime` before the first session
/// is created. Must be called before any model is loaded.
/// Fails if the file is missing: ort would otherwise block forever on its
/// first session instead of reporting the load error.
pub fn set_ort_dylib(path: &str) -> Result<(), String> {
    if !Path::new(path).is_file() {
        return Err(format!("ONNX Runtime library not found at {path:?}"));
    }
    std::env::set_var("ORT_DYLIB_PATH", path);
    Ok(())
}

enum Engine {
    Batch(MoonshineModel),
    Streaming(StreamingModel),
}

struct Stream {
    state: StreamingState,
    agc: Agc,
    gate: VadGate,
    /// samples actually fed to the model (after the VAD gate opened)
    fed: usize,
    fed_at_last_partial: usize,
    last_partial: String,
    /// JNI keeps its original cadence and chunk handling. The desktop C ABI
    /// opts in to a session token and a configurable partial-decode schedule.
    desktop: Option<DesktopStream>,
}

struct DesktopStream {
    id: u64,
    interval_samples: usize,
    next_partial: usize,
}

pub struct Kotoba {
    engine: Engine,
    vad: transcribe_rs::vad::SileroVad,
    stream: Option<Stream>,
    pub model_name: String,
    /// Filled by a background thread (Harper's linter takes seconds to
    /// build on the tablet); until then polish() passes text through.
    polisher: Arc<Mutex<Option<polish::Polisher>>>,
    polisher_started: bool,
    /// The user's word list (see `dict`). Empty until `set_dictionary`.
    dictionary: dict::Dictionary,
}

/// Timing for the last finished utterance (milliseconds).
#[derive(Debug, Clone, Copy, Default)]
pub struct Timing {
    pub audio_ms: u64,
    pub speech_ms: u64,
    pub vad_ms: u64,
    pub infer_ms: u64,
}

static LAST_TIMING: std::sync::Mutex<Timing> = std::sync::Mutex::new(Timing {
    audio_ms: 0,
    speech_ms: 0,
    vad_ms: 0,
    infer_ms: 0,
});

pub fn last_timing() -> Timing {
    *LAST_TIMING.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_timing(t: Timing) {
    *LAST_TIMING.lock().unwrap_or_else(|e| e.into_inner()) = t;
}

impl Kotoba {
    /// Load a model directory plus the Silero VAD model.
    /// `accel`: "cpu" (ORT MLAS kernels, `threads` intra-op threads) or
    /// "xnnpack" (XNNPACK EP with a `threads`-sized pool, CPU EP fallback).
    pub fn load(
        model_dir: &Path,
        vad_model: &Path,
        threads: usize,
        accel: &str,
    ) -> Result<Self, String> {
        let threads = if threads == 0 { DEFAULT_THREADS } else { threads };
        let t0 = Instant::now();
        // Never Auto: on the macOS host it picks CoreML, which rejects the
        // streaming decoder's empty initial KV cache.
        use transcribe_rs::OrtAccelerator;
        let (acc, session_threads) = match accel {
            "xnnpack" => {
                transcribe_rs::accel::set_xnnpack_threads(threads);
                (OrtAccelerator::Xnnpack, 1)
            }
            "cpu" | "" => (OrtAccelerator::CpuOnly, threads),
            other => return Err(format!("unknown accelerator {other:?}")),
        };
        transcribe_rs::set_ort_accelerator(acc);
        let threads = session_threads;
        let engine = if model_dir.join("streaming_config.json").exists() {
            Engine::Streaming(
                StreamingModel::load(model_dir, threads, &Quantization::Int8)
                    .map_err(|e| format!("load streaming model {}: {e}", model_dir.display()))?,
            )
        } else {
            let variant = if dir_name(model_dir).contains("base") {
                MoonshineVariant::Base
            } else {
                MoonshineVariant::Tiny
            };
            Engine::Batch(
                MoonshineModel::load_with_threads(model_dir, variant, &Quantization::Int8, threads)
                    .map_err(|e| format!("load model {}: {e}", model_dir.display()))?,
            )
        };
        let vad = transcribe_rs::vad::SileroVad::new(vad_model, vad::THRESHOLD)
            .map_err(|e| format!("load VAD {}: {e}", vad_model.display()))?;
        log::info!(
            "kotoba: loaded {} ({accel}, {threads} threads) in {} ms",
            model_dir.display(),
            t0.elapsed().as_millis()
        );
        Ok(Self {
            engine,
            vad,
            stream: None,
            model_name: dir_name(model_dir),
            polisher: Arc::new(Mutex::new(None)),
            polisher_started: false,
            dictionary: dict::Dictionary::default(),
        })
    }

    /// Replace the personal dictionary (format: see `dict`). Returns the
    /// number of entries kept. An empty text clears it.
    pub fn set_dictionary(&mut self, text: &str) -> usize {
        self.dictionary = dict::Dictionary::parse(text);
        log::info!("kotoba: dictionary has {} entries", self.dictionary.len());
        self.dictionary.len()
    }

    /// The whole text pass over a final transcript: fillers, dictionary,
    /// spoken commands, Harper (if `FLAG_POLISH` and it is built), field
    /// mode. `flags`: see `refine::FLAG_*` and `refine::MODE_*`.
    pub fn refine(&self, text: &str, before_cursor: &str, flags: u32) -> refine::Refined {
        let opts = refine::Options::from_flags(flags);
        let t = Instant::now();
        let mut guard = self.polisher.lock().unwrap_or_else(|p| p.into_inner());
        let polisher = if opts.polish { guard.as_mut() } else { None };
        let harper = polisher.is_some();
        let out = refine::refine(text, before_cursor, &opts, &self.dictionary, polisher);
        // Dictated text is private. Log timing and what ran, never the words.
        log::info!(
            "kotoba: refine {} us (harper={harper}, undo={})",
            t.elapsed().as_micros(),
            out.undo_previous
        );
        out
    }

    /// Harper pass over a final transcript. `before_cursor` is the text
    /// already in the field (decides sentence-start casing). Returns the
    /// input unchanged if the polisher is still being built.
    pub fn polish(&self, text: &str, before_cursor: &str) -> String {
        let mut guard = self.polisher.lock().unwrap_or_else(|p| p.into_inner());
        let Some(p) = guard.as_mut() else {
            log::info!("kotoba: polish skipped (still loading)");
            return text.to_string();
        };
        let t = Instant::now();
        let (out, fixes) = p.polish(text, polish::ends_mid_sentence(before_cursor));
        // A correction can contain private dictated text. Log timing and counts only.
        log::info!("kotoba: polish {} us, {} fix(es)", t.elapsed().as_micros(), fixes.len());
        out
    }

    /// Start building the Harper polisher in the background (idempotent).
    /// Only called when polish is enabled: it costs memory and ~6 s of one
    /// low-priority core on the tablet.
    pub fn polish_prepare(&mut self) {
        if !self.polisher_started {
            self.polisher_started = true;
            spawn_polisher(self.polisher.clone());
        }
    }

    /// True once the Harper linter is built.
    pub fn polish_ready(&self) -> bool {
        self.polisher.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn is_streaming(&self) -> bool {
        matches!(self.engine, Engine::Streaming(_))
    }

    /// One-shot: VAD-trim then transcribe a whole utterance.
    pub fn transcribe(&mut self, pcm: &[f32]) -> Result<String, String> {
        let t0 = Instant::now();
        let mut pcm = pcm.to_vec();
        Agc::new().process(&mut pcm);
        let pcm = &pcm[..];
        let speech = trim_silence(&mut self.vad, pcm)?;
        let vad_ms = t0.elapsed().as_millis() as u64;
        let t1 = Instant::now();
        let text = match speech {
            None => String::new(),
            Some(range) => {
                let s = &pcm[range];
                match &mut self.engine {
                    Engine::Batch(m) => m
                        .transcribe_with(s, &MoonshineParams::default())
                        .map(|r| r.text)
                        .map_err(|e| format!("transcribe: {e}"))?,
                    Engine::Streaming(m) => {
                        let mut st = m.stream_start();
                        m.stream_push(&mut st, s, i32::MAX)
                            .map_err(|e| format!("stream push: {e}"))?;
                        m.stream_decode(&mut st, true, secs(s.len()))
                            .map_err(|e| format!("stream decode: {e}"))?
                    }
                }
            }
        };
        set_timing(Timing {
            audio_ms: ms(pcm.len()),
            speech_ms: 0,
            vad_ms,
            infer_ms: t1.elapsed().as_millis() as u64,
        });
        Ok(clean(&text))
    }

    /// Begin an incremental utterance (streaming models only).
    pub fn stream_begin(&mut self) -> Result<(), String> {
        let Engine::Streaming(m) = &mut self.engine else {
            return Err("stream_begin: model is not a streaming model".into());
        };
        use transcribe_rs::vad::Vad;
        self.vad.reset();
        self.stream = Some(Stream {
            state: m.stream_start(),
            agc: Agc::new(),
            gate: VadGate::new(),
            fed: 0,
            fed_at_last_partial: 0,
            last_partial: String::new(),
            desktop: None,
        });
        Ok(())
    }

    /// Feed captured audio. Returns `Some(partial)` when the partial text
    /// changed, `None` otherwise. Pass `allow_partial = false` when the caller
    /// is behind real time: encoding still happens, the (costly) partial
    /// decode is skipped.
    pub fn stream_push(&mut self, pcm: &[f32], allow_partial: bool) -> Result<Option<String>, String> {
        let Engine::Streaming(m) = &mut self.engine else {
            return Err("stream_push: model is not a streaming model".into());
        };
        let st = self.stream.as_mut().ok_or("stream_push before stream_begin")?;
        let mut pcm = pcm.to_vec();
        st.agc.process(&mut pcm);
        let voiced = st.gate.push(&mut self.vad, &pcm)?;
        if voiced.is_empty() {
            return Ok(None);
        }
        st.fed += voiced.len();
        // Desktop deadlines stay anchored to the original audio clock. Rounding
        // up to the next 30 ms VAD frame must not accumulate over a long stream.
        let partial_due = allow_partial && match &st.desktop {
            Some(d) => st.fed >= d.next_partial,
            None => secs(st.fed - st.fed_at_last_partial) >= PARTIAL_EVERY_SECS,
        };
        // a due partial forces an encode so it sees the newest audio
        let min_frames = if partial_due { 1 } else { ENCODE_MIN_FRAMES };
        m.stream_push(&mut st.state, &voiced, min_frames)
            .map_err(|e| format!("stream push: {e}"))?;
        if !partial_due {
            return Ok(None);
        }
        st.fed_at_last_partial = st.fed;
        if let Some(d) = &mut st.desktop {
            d.next_partial = (st.fed / d.interval_samples + 1) * d.interval_samples;
        }
        let text = clean(
            &m.stream_decode(&mut st.state, false, secs(st.fed))
                .map_err(|e| format!("stream decode: {e}"))?,
        );
        if text.is_empty() || text == st.last_partial {
            return Ok(None);
        }
        st.last_partial = text.clone();
        Ok(Some(text))
    }

    /// Finish the utterance: flush lookahead, final decode.
    pub fn stream_end(&mut self) -> Result<String, String> {
        let Engine::Streaming(m) = &mut self.engine else {
            return Err("stream_end: model is not a streaming model".into());
        };
        let mut st = self.stream.take().ok_or("stream_end before stream_begin")?;
        let t1 = Instant::now();
        if st.fed == 0 || !st.gate.heard_speech() {
            set_timing(Timing::default());
            return Ok(String::new());
        }
        if st.desktop.is_some() {
            // Preserve a partial Silero frame at key-up (at most 29.94 ms).
            // Moonshine will pad its own 80 ms frontend block on flush.
            let tail = st.gate.voiced_tail();
            if !tail.is_empty() {
                m.stream_push(&mut st.state, tail, i32::MAX)
                    .map_err(|e| format!("stream tail: {e}"))?;
                st.fed += tail.len();
            }
        }
        m.stream_flush(&mut st.state)
            .map_err(|e| format!("stream flush: {e}"))?;
        let flush_ms = t1.elapsed().as_millis() as u64;
        let text = m
            .stream_decode(&mut st.state, false, secs(st.fed))
            .map_err(|e| format!("stream final: {e}"))?;
        let infer_ms = t1.elapsed().as_millis() as u64;
        log::info!(
            "kotoba: final flush={flush_ms}ms decode={}ms speech={}ms",
            infer_ms - flush_ms,
            ms(st.fed)
        );
        set_timing(Timing {
            audio_ms: ms(st.gate.total_samples()),
            speech_ms: ms(st.fed),
            vad_ms: flush_ms,
            infer_ms,
        });
        Ok(clean(&text))
    }
}

fn dir_name(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn secs(n: usize) -> f32 {
    n as f32 / SAMPLE_RATE as f32
}

fn ms(n: usize) -> u64 {
    (n as u64 * 1000) / SAMPLE_RATE as u64
}

pub(crate) fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}


/// Build the Harper polisher on its own low-priority thread.
fn spawn_polisher(out: Arc<Mutex<Option<polish::Polisher>>>) {
    let _ = std::thread::Builder::new()
        .name("kotoba-harper".into())
        .spawn(move || {
            lower_thread_priority();
            let t = Instant::now();
            match std::panic::catch_unwind(polish::Polisher::new) {
                Ok(p) => {
                    *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
                    log::info!("kotoba: harper ready in {} ms", t.elapsed().as_millis());
                }
                Err(_) => log::error!("kotoba: harper init panicked; polish disabled"),
            }
        });
}

/// Nice the calling thread so background setup never competes with
/// recognition on the tablet's 4 slow cores.
fn lower_thread_priority() {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    unsafe {
        let tid = libc::gettid();
        libc::setpriority(libc::PRIO_PROCESS, tid as libc::id_t, 10);
    }
}
