use crate::AudioError;

#[derive(Clone, Debug)]
pub struct PlaybackBuffer {
    _private: (),
}

impl PlaybackBuffer {
    pub fn new(_capacity_frames: usize) -> Result<Self, AudioError> {
        todo!()
    }

    pub fn push(&self, _samples: &[f32]) -> usize {
        todo!()
    }

    pub fn free(&self) -> usize {
        todo!()
    }

    pub fn len(&self) -> usize {
        todo!()
    }

    pub fn is_empty(&self) -> bool {
        todo!()
    }

    pub fn capacity(&self) -> usize {
        todo!()
    }

    pub fn render(&self, _out: &mut [f32]) -> usize {
        todo!()
    }

    pub fn played_frames(&self) -> u64 {
        todo!()
    }

    pub fn underruns(&self) -> u64 {
        todo!()
    }

    pub fn pause(&self) {
        todo!()
    }

    pub fn resume(&self) {
        todo!()
    }

    pub fn is_paused(&self) -> bool {
        todo!()
    }

    pub fn flush(&self) -> usize {
        todo!()
    }
}
