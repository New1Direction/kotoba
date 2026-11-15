//! Causal automatic gain control, applied before VAD and recognition.
//!
//! The tablet's VOICE_RECOGNITION/MIC capture can be very quiet (speech
//! peaks around -38 dBFS from arm's length). Silero and Moonshine both
//! degrade badly at that level, so boost quiet input towards TARGET with a
//! bounded gain. Loud input (peak envelope >= TARGET) passes at unity gain.

const TARGET: f32 = 0.3;
/// +22 dB. Higher lets room noise open the VAD gate.
const MAX_GAIN: f32 = 12.0;
/// Envelope floor: below this we assume noise and cap the gain.
const FLOOR: f32 = TARGET / MAX_GAIN;
const BLOCK: usize = 160; // 10 ms
/// Envelope release per 10 ms block (~1.5 s time constant).
const RELEASE: f32 = 0.9934;
/// Gain rise per block towards a higher target (slow, avoids pumping).
const RISE: f32 = 0.05;

pub struct Agc {
    env: f32,
    gain: f32,
}

impl Default for Agc {
    fn default() -> Self {
        Self::new()
    }
}

impl Agc {
    pub fn new() -> Self {
        Self { env: FLOOR, gain: MAX_GAIN }
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }

    pub fn process(&mut self, x: &mut [f32]) {
        for block in x.chunks_mut(BLOCK) {
            let peak = block.iter().fold(0f32, |m, v| m.max(v.abs()));
            self.env = if peak > self.env { peak } else { self.env * RELEASE + peak * (1.0 - RELEASE) };
            let want = (TARGET / self.env.max(FLOOR)).clamp(1.0, MAX_GAIN);
            // drop instantly (no clipping on onsets), rise slowly
            self.gain = if want < self.gain { want } else { self.gain + (want - self.gain) * RISE };
            for v in block.iter_mut() {
                *v = (*v * self.gain).clamp(-1.0, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loud_input_is_untouched() {
        let mut a = Agc::new();
        let mut x: Vec<f32> = (0..16000).map(|i| (i as f32 * 0.05).sin() * 0.6).collect();
        let orig = x.clone();
        a.process(&mut x);
        // after the first block the gain has dropped to unity
        assert!(x[1600..].iter().zip(&orig[1600..]).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn quiet_input_is_boosted_without_clipping() {
        let mut a = Agc::new();
        let mut x: Vec<f32> = (0..32000).map(|i| (i as f32 * 0.05).sin() * 0.02).collect();
        a.process(&mut x);
        let peak = x[16000..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.2 && peak <= TARGET * 1.01, "peak {peak}");
    }
}
