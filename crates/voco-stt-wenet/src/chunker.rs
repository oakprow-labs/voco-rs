use crate::Fbank;

/// Feature frames the model reads at a time.
pub(crate) const CHUNK_FRAMES: usize = 67;
/// Feature frames from the start of one chunk to the start of the next. The other three are the
/// look-ahead of the model's first layers.
const STEP_FRAMES: usize = 64;
/// Samples between the starts of two chunks: 640 ms.
pub(crate) const STEP_SAMPLES: usize = STEP_FRAMES * 160;
/// Samples a chunk reads beyond its step.
const LOOK_AHEAD: usize = (CHUNK_FRAMES - STEP_FRAMES - 1) * 160 + 400;
/// Samples of silence the steps cover after the audio, 320 ms: the model gives a token up to that
/// long after its sound.
const SILENCE: usize = 5_120;

pub(crate) type Chunk = [[f32; Fbank::BINS]];

/// Cuts an utterance into the overlapping chunks of features the model reads.
#[derive(Debug, Default)]
pub(crate) struct Chunker {
    fbank: Fbank,
    frames: Vec<[f32; Fbank::BINS]>,
    samples: usize,
}

impl Chunker {
    /// Adds audio and passes each chunk it completes to `score`, stopping at its first error.
    pub(crate) fn push<E>(
        &mut self,
        samples: &[f32],
        mut score: impl FnMut(&Chunk) -> Result<(), E>,
    ) -> Result<(), E> {
        self.samples += samples.len();
        self.frames.extend(self.fbank.push(samples));
        while let Some(chunk) = self.frames.get(..CHUNK_FRAMES) {
            score(chunk)?;
            self.frames.drain(..STEP_FRAMES);
        }
        Ok(())
    }

    /// Ends the utterance: adds silence until the steps of the chunks cover all of its audio and
    /// 320 ms more, which takes one or two chunks.
    pub(crate) fn finish<E>(mut self, score: impl FnMut(&Chunk) -> Result<(), E>) -> Result<(), E> {
        if self.samples == 0 {
            return Ok(());
        }
        let steps = (self.samples + SILENCE).div_ceil(STEP_SAMPLES);
        let silence = steps * STEP_SAMPLES + LOOK_AHEAD - self.samples;
        self.push(&vec![0.0; silence], score)
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    /// The samples that make `frames` feature frames.
    fn audio(frames: usize) -> usize {
        (frames - 1) * 160 + 400
    }

    fn noise(samples: usize) -> Vec<f32> {
        (0..samples).map(|i| (i as f32 * i as f32).sin()).collect()
    }

    /// The chunks while audio arrives, and with those of the end.
    fn chunks(samples: &[f32], piece: usize) -> (usize, Vec<Vec<[f32; Fbank::BINS]>>) {
        let mut chunks = Vec::new();
        let mut keep = |chunk: &Chunk| {
            chunks.push(chunk.to_vec());
            Ok::<_, Infallible>(())
        };
        let mut chunker = Chunker::default();
        let mut live = 0;
        for part in samples.chunks(piece) {
            _ = chunker.push(part, |chunk| {
                live += 1;
                keep(chunk)
            });
        }
        _ = chunker.finish(keep);
        (live, chunks)
    }

    #[test]
    fn a_chunk_is_ready_at_67_frames_and_the_next_64_later() {
        for (frames, ready) in [(66, 0), (67, 1), (68, 1), (130, 1), (131, 2), (132, 2)] {
            let (live, _) = chunks(&noise(audio(frames)), 1_600);
            assert_eq!(live, ready, "{frames} frames");
        }
    }

    #[test]
    fn chunks_overlap_by_three_frames() {
        let samples = noise(audio(131));
        let (_, chunks) = chunks(&samples, samples.len());
        let frames = Fbank::new().push(&samples);
        assert!(chunks[0] == frames[..67]);
        assert!(chunks[1] == frames[64..131]);
    }

    /// The steps have to reach 320 ms past the audio: up to 5,120 samples into a step leave room.
    #[test]
    fn the_end_is_padded_until_the_steps_cover_the_audio_and_the_silence_after_it() {
        for (samples, live, all) in [
            (0, 0, 0),
            (1, 0, 1),
            (399, 0, 1),
            (5_120, 0, 1),
            (5_121, 0, 2),
            (10_959, 0, 2),
            (10_960, 1, 2),
            (15_360, 1, 2),
            (15_361, 1, 3),
            (21_199, 1, 3),
            (21_200, 2, 3),
        ] {
            let (ready, chunks) = chunks(&noise(samples), 160);
            assert_eq!((ready, chunks.len()), (live, all), "{samples} samples");
        }
    }

    #[test]
    fn the_padding_is_silence() {
        let samples = noise(1_600);
        let (_, chunks) = chunks(&samples, 1_600);
        let padded = [samples, vec![0.0; 20_000]].concat();
        assert!(chunks[0] == Fbank::new().push(&padded)[..67]);
    }

    #[test]
    fn an_error_stops_the_chunks() {
        let mut calls = 0;
        let result = Chunker::default().push(&noise(audio(131)), |_| {
            calls += 1;
            Err("no")
        });
        assert_eq!((result, calls), (Err("no"), 1));
    }
}
