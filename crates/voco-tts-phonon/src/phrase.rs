use voco_core::{AudioFrame, TextRange, TtsOutput};

use crate::engine::SAMPLE_RATE;

#[cfg(test)]
mod tests;

/// Longest frame: 80 ms.
const FRAME: usize = SAMPLE_RATE as usize * 80 / 1000;
/// Audio kept back until it is known whether the phrase goes on: 10 ms.
const TAIL: usize = SAMPLE_RATE as usize / 100;

/// Cuts the audio of one phrase into frames and says what text each of them completes.
///
/// The model gives no times for words, and a frame counts as having spoken the whole range it
/// carries. So only the phrase's last frame carries its text, and the others an empty range.
pub(crate) struct Phrase {
    text: TextRange,
    held: Vec<f32>,
}

impl Phrase {
    pub(crate) fn new(text: TextRange) -> Self {
        Self {
            text,
            held: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, chunk: &[f32]) -> Vec<TtsOutput> {
        self.held.extend(chunk.iter().copied().map(in_range));
        let ready = self.held.len().saturating_sub(TAIL);
        let start = self.text.start;
        let ready: Vec<_> = self.held.drain(..ready).collect();
        ready
            .chunks(FRAME)
            .map(|samples| audio(samples.to_vec(), start..start))
            .collect()
    }

    /// The end of the phrase, or `None` if it had no audio.
    pub(crate) fn finish(self) -> Option<TtsOutput> {
        (!self.held.is_empty()).then(|| audio(self.held, self.text))
    }
}

fn audio(samples: Vec<f32>, covers_text_range: TextRange) -> TtsOutput {
    TtsOutput::Audio {
        frame: AudioFrame::new(samples, SAMPLE_RATE),
        covers_text_range,
    }
}

fn in_range(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample.clamp(-1.0, 1.0)
    }
}
