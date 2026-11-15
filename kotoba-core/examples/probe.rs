// Probe: isolate incremental-streaming quality issues.
use std::path::Path;
use transcribe_rs::onnx::moonshine::StreamingModel;
use transcribe_rs::onnx::Quantization;
fn run(m: &mut StreamingModel, pcm: &[f32], chunk: usize, partial_every: usize) -> String {
    let mut st = m.stream_start();
    let mut n = 0;
    for (i, c) in pcm.chunks(chunk).enumerate() {
        m.stream_push(&mut st, c, 80).unwrap();
        n += c.len();
        if partial_every > 0 && i % partial_every == partial_every - 1 {
            m.stream_decode(&mut st, false, n as f32 / 16000.0).unwrap();
        }
    }
    m.stream_decode(&mut st, true, n as f32 / 16000.0).unwrap()
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut m = StreamingModel::load(Path::new(&a[1]), 4, &Quantization::Int8).unwrap();
    let mut r = hound::WavReader::open(&a[2]).unwrap();
    let pcm: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
    let trimmed = &pcm[16000 - 4800..pcm.len() - 12800 + 4800];
    println!("full  one-chunk      : {}", run(&mut m, &pcm, 1280, 0));
    println!("full  1600 no-partial: {}", run(&mut m, &pcm, 1600, 0));
    println!("full  1600 partials  : {}", run(&mut m, &pcm, 1600, 6));
    println!("trim  1600 no-partial: {}", run(&mut m, trimmed, 1600, 0));
    println!("trim  1600 partials  : {}", run(&mut m, trimmed, 1600, 6));
}
