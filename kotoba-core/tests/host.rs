//! Host tests: transcribe WAV fixtures on the dev machine before Android.
//! Needs `scripts/fetch.sh` to have run (models + host libonnxruntime).

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Instant;

use kotoba_core::Kotoba;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn setup() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("ORT_DYLIB_PATH").is_none() {
            let lib = std::fs::read_dir(root().join("third_party"))
                .expect("third_party/ missing: run scripts/fetch.sh")
                .filter_map(|e| e.ok())
                .map(|e| e.path().join("lib/libonnxruntime.dylib"))
                .find(|p| p.exists())
                .expect("host libonnxruntime not found: run scripts/fetch.sh");
            kotoba_core::set_ort_dylib(lib.to_str().unwrap()).unwrap();
        }
    });
}

fn wav(name: &str) -> Vec<f32> {
    let p = root().join("kotoba-core/tests/fixtures").join(name);
    let mut r = hound::WavReader::open(&p).unwrap();
    assert_eq!(r.spec().sample_rate, 16_000);
    assert_eq!(r.spec().channels, 1);
    r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect()
}

fn load(model: &str) -> Kotoba {
    setup();
    Kotoba::load(
        &root().join("models").join(model),
        &root().join("models/silero_vad_v4.onnx"),
        4,
        "cpu",
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

fn words(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect()
}

fn check(text: &str, expect: &[&str]) {
    let w = words(text);
    let hits = expect.iter().filter(|e| w.contains(*e)).count();
    assert!(
        hits * 10 >= expect.len() * 8,
        "only {hits}/{} expected words in {text:?}",
        expect.len()
    );
}

const FOX: &[&str] = &["quick", "brown", "fox", "jumps", "over", "lazy", "dog"];
const REPORT: &[&str] = &["send", "report", "team", "before", "friday"];

#[test]
fn vad_trims_silence() {
    let mut k = load("moonshine-tiny");
    let silence = vec![0.0f32; 16_000 * 2];
    assert_eq!(k.transcribe(&silence).unwrap(), "");
}

#[test]
fn batch_tiny_transcribes_fixtures() {
    let mut k = load("moonshine-tiny");
    for (f, exp) in [("fox.wav", FOX), ("report.wav", REPORT)] {
        let pcm = wav(f);
        let t = Instant::now();
        let text = k.transcribe(&pcm).unwrap();
        let tm = kotoba_core::last_timing();
        eprintln!(
            "[tiny batch] {f}: {:?} ({} ms total, vad {} ms, infer {} ms, audio {} ms)",
            text,
            t.elapsed().as_millis(),
            tm.vad_ms,
            tm.infer_ms,
            tm.audio_ms
        );
        check(&text, exp);
    }
}

#[test]
fn streaming_tiny_partials_then_final() {
    streaming("moonshine-tiny-streaming-en");
}

#[test]
fn streaming_tiny_f32_partials_then_final() {
    streaming("moonshine-tiny-streaming-en-f32");
}

fn streaming(model: &str) {
    let mut k = load(model);
    assert!(k.is_streaming());
    for (f, exp) in [("fox.wav", FOX), ("report.wav", REPORT)] {
        let pcm = wav(f);
        k.stream_begin().unwrap();
        let mut partials = Vec::new();
        // simulate AudioRecord delivering 100 ms buffers
        for chunk in pcm.chunks(1600) {
            if let Some(p) = k.stream_push(chunk, true).unwrap() {
                partials.push(p);
            }
        }
        let t = Instant::now();
        let text = k.stream_end().unwrap();
        eprintln!(
            "[{model}] {f}: partials={partials:?} final={text:?} (release->text {} ms)",
            t.elapsed().as_millis()
        );
        assert!(!partials.is_empty(), "no partial text emitted");
        check(&text, exp);
    }
}

/// Far-field / quiet capture: -26 dB (x0.05). AGC must rescue it.
#[test]
fn quiet_input_still_transcribes() {
    let quiet = |f: &str| wav(f).into_iter().map(|x| x * 0.05).collect::<Vec<f32>>();
    let mut b = load("moonshine-tiny");
    let text = b.transcribe(&quiet("report.wav")).unwrap();
    eprintln!("[quiet batch] {text:?}");
    check(&text, REPORT);

    let mut s = load("moonshine-tiny-streaming-en-f32");
    s.stream_begin().unwrap();
    for c in quiet("fox.wav").chunks(1600) {
        s.stream_push(c, true).unwrap();
    }
    let text = s.stream_end().unwrap();
    eprintln!("[quiet stream] {text:?}");
    check(&text, FOX);
}

/// Trailing silence after speech must not be fed to the recogniser.
#[test]
fn streaming_drops_trailing_silence() {
    let mut s = load("moonshine-tiny-streaming-en-f32");
    let mut pcm = wav("report.wav");
    pcm.extend(std::iter::repeat(0.0f32).take(16_000 * 4));
    s.stream_begin().unwrap();
    for c in pcm.chunks(1600) {
        s.stream_push(c, false).unwrap();
    }
    let text = s.stream_end().unwrap();
    let t = kotoba_core::last_timing();
    eprintln!("[trailing] {text:?} audio={}ms fed={}ms", t.audio_ms, t.speech_ms);
    check(&text, REPORT);
    assert!(t.speech_ms + 3_000 < t.audio_ms, "fed {}ms of {}ms", t.speech_ms, t.audio_ms);
}

/// Harper polish wired through the engine (after the background build).
#[test]
fn engine_polish() {
    let mut k = load("moonshine-tiny");
    assert_eq!(k.polish("i agree", ""), "i agree", "must pass through before prepare");
    k.polish_prepare();
    let t = std::time::Instant::now();
    while !k.polish_ready() {
        assert!(t.elapsed().as_secs() < 30, "harper never became ready");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(k.polish("i think this is an good idea.", ""), "I think this is a good idea.");
    assert_eq!(k.polish("The meeting moved.", "Also, "), "the meeting moved.");
}
