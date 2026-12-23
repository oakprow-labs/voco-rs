use std::num::NonZeroUsize;
use std::sync::Arc;

use rten::{ModelOptions, NodeId, RunOptions, ThreadPool, Value};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use voco_core::Error;

use crate::Fbank;
use crate::chunker::{CHUNK_FRAMES, Chunk};
use crate::tokens::BLANK;

/// Output frames of a chunk, 40 ms each.
const OUTPUT_FRAMES: usize = 16;
/// Output frames before the chunk that the model looks back on: four chunks.
const CACHE_FRAMES: usize = 4 * OUTPUT_FRAMES;
const BLOCKS: usize = 12;
const HEADS: usize = 4;
const WIDTH: usize = 256;
/// Frames the convolutions look back on.
const KERNEL_FRAMES: usize = 14;
/// Output frames the model has positions for: 200 s.
const POSITIONS: usize = 5_000;
/// Chunks after which the positions start again, so that an utterance can be of any length.
const RESTART: usize = (POSITIONS - CACHE_FRAMES) / OUTPUT_FRAMES;

/// The position of the first output frame of a chunk that `chunks` others come before.
fn position(chunks: usize) -> usize {
    CACHE_FRAMES + chunks % RESTART * OUTPUT_FRAMES
}

/// Turns chunks of features into tokens.
pub(crate) trait Network: Send + Sync {
    /// The best token of each output frame of the next chunk.
    fn score(&self, chunk: &Chunk, memory: &mut Memory) -> Result<Vec<usize>, Error>;
}

/// What the model keeps from one chunk of an utterance to the next.
pub(crate) struct Memory {
    pub(crate) chunks: usize,
    attention: Tensor<f32>,
    convolution: Tensor<f32>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            chunks: 0,
            attention: Tensor::zeros(&[BLOCKS, HEADS, CACHE_FRAMES, 2 * WIDTH / HEADS]),
            convolution: Tensor::zeros(&[BLOCKS, 1, WIDTH, KERNEL_FRAMES]),
        }
    }
}

/// The streaming ONNX export of the model, run by `rten`.
pub(crate) struct Wenet {
    model: rten::Model,
    options: RunOptions,
    inputs: [NodeId; 6],
    outputs: [NodeId; 3],
}

impl Wenet {
    pub(crate) fn load(onnx: Vec<u8>, threads: NonZeroUsize) -> Result<Self, Error> {
        // The export gives the lengths of three inputs the same name, `T`, though they differ. The
        // optimiser takes them for equal and the model then fails on its first chunk.
        Self::load_with(onnx, threads, false)
    }

    fn load_with(onnx: Vec<u8>, threads: NonZeroUsize, optimize: bool) -> Result<Self, Error> {
        let model = ModelOptions::with_all_ops()
            .enable_optimization(optimize)
            .load(onnx)
            .map_err(failed)?;
        let id = |name| model.node_id(name).map_err(failed);
        Ok(Self {
            inputs: [
                id("x")?,
                id("offset")?,
                id("required_cache_size")?,
                id("attn_cache")?,
                id("conv_cache")?,
                id("attn_mask")?,
            ],
            outputs: [
                id("log_probs")?,
                id("next_att_cache")?,
                id("next_conv_cache")?,
            ],
            options: RunOptions::default()
                .with_thread_pool(Some(Arc::new(ThreadPool::with_num_threads(threads.get())))),
            model,
        })
    }
}

impl Network for Wenet {
    fn score(&self, chunk: &Chunk, memory: &mut Memory) -> Result<Vec<usize>, Error> {
        let before = std::mem::take(memory);
        let seen = before.chunks * OUTPUT_FRAMES;
        let filled: Vec<_> = (0..CACHE_FRAMES + OUTPUT_FRAMES)
            .map(|frame| i32::from(frame + seen >= CACHE_FRAMES))
            .collect();
        let inputs: [Value; 6] = [
            Tensor::from_data(&[1, CHUNK_FRAMES, Fbank::BINS], chunk.concat()).into(),
            Tensor::from_data(&[1], vec![position(before.chunks) as i32]).into(),
            Tensor::from_data(&[1], vec![CACHE_FRAMES as i32]).into(),
            before.attention.into(),
            before.convolution.into(),
            Tensor::from_data(&[1, 1, CACHE_FRAMES + OUTPUT_FRAMES], filled).into(),
        ];
        let inputs = self.inputs.into_iter().zip(inputs.map(Into::into));
        let [scores, attention, convolution] = self
            .model
            .run_n(inputs.collect(), self.outputs, Some(self.options.clone()))
            .map_err(failed)?;
        *memory = Memory {
            chunks: before.chunks + 1,
            attention: attention.try_into().map_err(failed)?,
            convolution: convolution.try_into().map_err(failed)?,
        };
        let scores: NdTensor<f32, 3> = scores.try_into().map_err(failed)?;
        Ok(scores.lanes(2).map(best).collect())
    }
}

fn best<'a>(scores: impl Iterator<Item = &'a f32>) -> usize {
    let best = scores.enumerate().max_by(|(_, a), (_, b)| a.total_cmp(b));
    best.map_or(BLANK, |(id, _)| id)
}

fn failed(error: impl std::fmt::Display) -> Error {
    Error::Backend(format!("the speech-to-text model failed: {error}"))
}

#[cfg(test)]
mod tests {
    use std::ops::Range;
    use std::path::Path;

    use super::*;
    use crate::WenetModel;

    fn onnx() -> Option<Vec<u8>> {
        let Some(dir) = std::env::var_os("VOCO_STT_WENET_DIR") else {
            eprintln!("skipped: set VOCO_STT_WENET_DIR to the directory of the model files to run");
            return None;
        };
        let (onnx, _) = WenetModel::Fp32.read(Path::new(&dir)).expect("the files");
        Some(onnx)
    }

    #[test]
    fn the_positions_advance_and_start_again_before_the_table_ends() {
        for (chunks, first) in [
            (0, 64),
            (1, 80),
            (307, 4_976),
            (308, 64),
            (309, 80),
            (616, 64),
        ] {
            assert_eq!(position(chunks), first, "{chunks} chunks");
        }
        assert!((0..1_000).all(|chunks| position(chunks) + OUTPUT_FRAMES <= POSITIONS));
    }

    /// No other test here asks for three threads.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_model_computes_on_the_threads_asked_for() {
        let Some(onnx) = onnx() else { return };
        let three = NonZeroUsize::MIN.saturating_add(2);
        let _network = Wenet::load(onnx, three).expect("the model");
        let running = |name: &str| {
            let threads = std::fs::read_dir("/proc/self/task").expect("the threads");
            threads
                .filter_map(|thread| std::fs::read_to_string(thread.ok()?.path().join("comm")).ok())
                .any(|thread| thread.trim() == name)
        };
        let started = std::time::Instant::now();
        while !running("rten-2") {
            assert!(started.elapsed().as_secs() < 20, "no third thread");
            std::thread::yield_now();
        }
        assert!(!running("rten-3"));
    }

    /// Once this fails, `rten` loads the export correctly and `load` can optimise it.
    #[test]
    fn the_optimiser_still_breaks_the_model() {
        let Some(onnx) = onnx() else { return };
        let score = |optimize| {
            let network = Wenet::load_with(onnx.clone(), NonZeroUsize::MIN, optimize)?;
            network.score(&[[0.0; Fbank::BINS]; CHUNK_FRAMES], &mut Memory::default())
        };
        assert_eq!(score(false).map(|ids| ids.len()), Ok(OUTPUT_FRAMES));
        assert!(score(true).is_err());
    }

    /// What the model remembers of the newest chunk depends on all it could look back on.
    #[test]
    fn the_model_looks_back_on_the_chunks_it_has_seen_and_no_further() {
        let Some(onnx) = onnx() else { return };
        let network = Wenet::load(onnx, NonZeroUsize::MIN).expect("the model");
        let newest = |memory: &mut Memory| {
            network
                .score(&[[10.0; Fbank::BINS]; CHUNK_FRAMES], memory)
                .expect("tokens");
            let newest = CACHE_FRAMES - OUTPUT_FRAMES..;
            memory.attention.slice((.., .., newest)).to_vec()
        };
        let after = |chunks, marked: Range<usize>| {
            let mut memory = Memory {
                chunks,
                ..Memory::default()
            };
            memory.attention.slice_mut((.., .., marked)).fill(1.0);
            newest(&mut memory)
        };
        let filled = CACHE_FRAMES - OUTPUT_FRAMES;
        assert!(after(0, 0..CACHE_FRAMES) == after(0, 0..0));
        assert!(after(1, 0..filled) == after(1, 0..0));
        assert!(after(1, filled..filled + 1) != after(1, 0..0));

        let mut memory = Memory::default();
        let first = newest(&mut memory);
        newest(&mut memory);
        let before = CACHE_FRAMES - 2 * OUTPUT_FRAMES..CACHE_FRAMES - OUTPUT_FRAMES;
        assert!(memory.attention.slice((.., .., before)).to_vec() == first);
    }
}
