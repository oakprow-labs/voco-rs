use crate::Error;

#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

pub fn write_wav(_audio: &Audio) -> Vec<u8> {
    Vec::new()
}

pub fn read_wav(_bytes: &[u8]) -> Result<Audio, Error> {
    Err(Error::NotImplemented)
}
