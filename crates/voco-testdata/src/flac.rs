use claxon::FlacReader;

use crate::{Audio, Error, read_wav};

/// Decodes a 16-bit mono FLAC stream.
///
/// Samples are divided by 32768, so the result lies in `-1.0..=1.0`.
///
/// # Errors
///
/// Returns [`Error::InvalidFlac`] if the stream is malformed, is not 16-bit
/// mono, or its frames hold a different number of samples than the stream info
/// promises.
pub fn read_flac(bytes: &[u8]) -> Result<Audio, Error> {
    let mut reader = FlacReader::new(bytes).map_err(invalid)?;
    let info = reader.streaminfo();
    if info.channels != 1 || info.bits_per_sample != 16 {
        return Err(Error::InvalidFlac(format!(
            "only 16-bit mono is supported, not {}-bit with {} channels",
            info.bits_per_sample, info.channels
        )));
    }
    let samples = reader
        .samples()
        .map(|sample| sample.map(|s| s as f32 / 32768.0).map_err(invalid))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(total) = info.samples
        && total != samples.len() as u64
    {
        return Err(Error::InvalidFlac(format!(
            "stream info promises {total} samples, the frames hold {}",
            samples.len()
        )));
    }
    Ok(Audio {
        sample_rate: info.sample_rate,
        samples,
    })
}

/// Decodes a clip as FLAC if it starts with the `fLaC` marker, otherwise as WAV.
///
/// See [`read_flac`] and [`read_wav`] for the supported formats and errors.
pub fn read_audio(bytes: &[u8]) -> Result<Audio, Error> {
    if bytes.starts_with(b"fLaC") {
        read_flac(bytes)
    } else {
        read_wav(bytes)
    }
}

fn invalid(error: claxon::Error) -> Error {
    Error::InvalidFlac(error.to_string())
}
