//! Silero VAD helpers: offline trimming and an online gate for streaming.

use std::collections::VecDeque;
use std::ops::Range;

use transcribe_rs::vad::{SileroVad, Vad};

/// Input is AGC-normalised, so the noise floor is boosted too: stay at 0.5.
pub const THRESHOLD: f32 = 0.5;
/// Silero v4 frame: 30 ms at 16 kHz.
pub const FRAME: usize = 480;
/// Audio kept before the first voiced frame (onsets are soft).
const PRE_ROLL: usize = 16_000 * 500 / 1000;
/// Audio kept after the last voiced frame (word tails).
const POST_ROLL: usize = 16_000 * 300 / 1000;

/// Find the voiced span of `pcm`, padded by pre/post roll.
/// Returns `None` when no frame is classified as speech.
pub fn trim_silence(vad: &mut SileroVad, pcm: &[f32]) -> Result<Option<Range<usize>>, String> {
    vad.reset();
    let mut first = None;
    let mut last = 0usize;
    for (i, frame) in pcm.chunks_exact(FRAME).enumerate() {
        if vad.is_speech(frame).map_err(|e| format!("vad: {e}"))? {
            first.get_or_insert(i);
            last = i;
        }
    }
    Ok(first.map(|f| {
        let start = (f * FRAME).saturating_sub(PRE_ROLL);
        let end = ((last + 1) * FRAME + POST_ROLL).min(pcm.len());
        start..end
    }))
}

/// Pauses longer than this inside an utterance are kept (up to this length)
/// when speech resumes; the rest of the silence is dropped.
const MAX_KEPT_PAUSE: usize = 16_000 * 600 / 1000;

/// Online gate: swallows leading silence, passes speech (with a pre-roll
/// captured just before the onset), and holds back silence once it has
/// lasted POST_ROLL: held audio is released (capped) only if speech resumes,
/// so trailing silence is never encoded or decoded.
pub struct VadGate {
    open: bool,
    pending: Vec<f32>,
    pre: VecDeque<f32>,
    total: usize,
    silence_run: usize,
    held: Vec<f32>,
}

impl Default for VadGate {
    fn default() -> Self {
        Self::new()
    }
}

impl VadGate {
    pub fn new() -> Self {
        Self {
            open: false,
            pending: Vec::new(),
            pre: VecDeque::with_capacity(PRE_ROLL + FRAME),
            total: 0,
            silence_run: 0,
            held: Vec::new(),
        }
    }

    pub fn heard_speech(&self) -> bool {
        self.open
    }

    pub fn total_samples(&self) -> usize {
        self.total
    }

    /// A final sub-frame is still part of an open utterance unless the gate
    /// has already stopped forwarding trailing silence.
    pub(crate) fn voiced_tail(&self) -> &[f32] {
        if self.open && self.silence_run < POST_ROLL {
            &self.pending
        } else {
            &[]
        }
    }

    /// Returns the samples that should be fed to the recogniser now.
    pub fn push(&mut self, vad: &mut SileroVad, pcm: &[f32]) -> Result<Vec<f32>, String> {
        self.total += pcm.len();
        self.pending.extend_from_slice(pcm);
        if self.open {
            return self.push_open(vad);
        }
        let mut consumed = 0;
        while self.pending.len() - consumed >= FRAME {
            let frame = &self.pending[consumed..consumed + FRAME];
            let voiced = vad.is_speech(frame).map_err(|e| format!("vad: {e}"))?;
            if voiced {
                self.open = true;
                let mut out: Vec<f32> = self.pre.drain(..).collect();
                out.extend_from_slice(frame);
                self.pending.drain(..consumed + FRAME);
                out.extend(self.push_open(vad)?);
                return Ok(out);
            }
            self.pre.extend(frame.iter().copied());
            while self.pre.len() > PRE_ROLL {
                self.pre.pop_front();
            }
            consumed += FRAME;
        }
        self.pending.drain(..consumed);
        Ok(Vec::new())
    }

    fn push_open(&mut self, vad: &mut SileroVad) -> Result<Vec<f32>, String> {
        let mut out = Vec::new();
        let mut consumed = 0;
        while self.pending.len() - consumed >= FRAME {
            let frame = &self.pending[consumed..consumed + FRAME];
            consumed += FRAME;
            if vad.is_speech(frame).map_err(|e| format!("vad: {e}"))? {
                if !self.held.is_empty() {
                    let keep = self.held.len().min(MAX_KEPT_PAUSE);
                    let start = self.held.len() - keep;
                    out.extend_from_slice(&self.held[start..]);
                    self.held.clear();
                }
                self.silence_run = 0;
                out.extend_from_slice(frame);
            } else {
                self.silence_run += FRAME;
                if self.silence_run <= POST_ROLL {
                    out.extend_from_slice(frame);
                } else {
                    self.held.extend_from_slice(frame);
                    if self.held.len() > MAX_KEPT_PAUSE * 2 {
                        self.held.drain(..FRAME);
                    }
                }
            }
        }
        self.pending.drain(..consumed);
        Ok(out)
    }
}
