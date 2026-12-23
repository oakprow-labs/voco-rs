use rten_tensor::Tensor;
use voco_core::Error;

use crate::chunker::Chunk;

/// Output frames of a chunk, 40 ms each.
const OUTPUT_FRAMES: usize = 16;
/// Output frames before the chunk that the model looks back on: four chunks.
const CACHE_FRAMES: usize = 4 * OUTPUT_FRAMES;
const BLOCKS: usize = 12;
const HEADS: usize = 4;
const WIDTH: usize = 256;
/// Frames the convolutions look back on.
const KERNEL_FRAMES: usize = 14;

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
