use crate::Error;

const HEADER_LEN: usize = 44;

/// Mono audio held as floating-point samples.
///
/// Samples are nominally in `-1.0..=1.0`, where 1.0 is full scale.
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    /// Samples per second, in hertz. Never zero for audio read from a file.
    pub sample_rate: u32,
    /// The samples in time order, one per frame (the audio is mono).
    pub samples: Vec<f32>,
}

/// Encodes `audio` as a mono 16-bit PCM WAV file with a 44-byte header.
///
/// Each sample is scaled by 32768, rounded to the nearest integer and clamped to
/// the `i16` range, so values outside `-1.0..=1.0` saturate rather than wrap. A
/// round trip through [`read_wav`] therefore agrees to within one PCM step.
pub fn write_wav(audio: &Audio) -> Vec<u8> {
    let data_len = u32::try_from(audio.samples.len() * 2).unwrap_or(u32::MAX - 36);
    let mut out = Vec::with_capacity(HEADER_LEN + audio.samples.len() * 2);
    out.extend(b"RIFF");
    out.extend((36 + data_len).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(audio.sample_rate.to_le_bytes());
    out.extend((audio.sample_rate.wrapping_mul(2)).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data_len.to_le_bytes());
    for sample in &audio.samples {
        let value = (sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        out.extend(value.to_le_bytes());
    }
    out
}

/// Decodes a mono 16-bit PCM WAV file.
///
/// Chunks other than `fmt ` and `data` are skipped. Samples are divided by
/// 32768, so the result lies in `-1.0..=1.0`.
///
/// # Errors
///
/// Returns [`Error::InvalidWav`] if the bytes are not a RIFF/WAVE file, a chunk
/// is truncated, the `data` chunk is missing, comes before `fmt `, or has an odd
/// length, or the format is anything but PCM, one channel, 16 bits at a non-zero
/// sample rate. A `WAVE_FORMAT_EXTENSIBLE` header is accepted when its sub-format
/// is PCM, its extension is complete (at least 22 bytes) and its valid bits are 16.
pub fn read_wav(bytes: &[u8]) -> Result<Audio, Error> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(invalid("not a RIFF/WAVE file"));
    }
    let mut format: Option<u32> = None;
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = le_u32(&bytes[pos + 4..]) as usize;
        let body_start = pos + 8;
        let body = bytes
            .get(body_start..body_start.saturating_add(len))
            .ok_or_else(|| invalid("truncated chunk"))?;
        match id {
            b"fmt " => format = Some(parse_fmt(body)?),
            b"data" => {
                let rate = format.ok_or_else(|| invalid("data chunk before fmt chunk"))?;
                if body.len() % 2 != 0 {
                    return Err(invalid("odd data length"));
                }
                let samples = body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
                    .collect();
                return Ok(Audio {
                    sample_rate: rate,
                    samples,
                });
            }
            _ => {}
        }
        pos = body_start + len + (len & 1);
    }
    Err(invalid("no data chunk"))
}

const EXTENSIBLE: u16 = 0xfffe;
const PCM_SUBFORMAT: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

fn parse_fmt(body: &[u8]) -> Result<u32, Error> {
    if body.len() < 16 {
        return Err(invalid("short fmt chunk"));
    }
    let tag = u16::from_le_bytes([body[0], body[1]]);
    let channels = u16::from_le_bytes([body[2], body[3]]);
    let rate = le_u32(&body[4..]);
    let bits = u16::from_le_bytes([body[14], body[15]]);
    let pcm = match tag {
        1 => true,
        EXTENSIBLE => is_pcm_extension(body),
        _ => false,
    };
    if !pcm || channels != 1 || bits != 16 {
        return Err(invalid("only PCM16 mono is supported"));
    }
    if rate == 0 {
        return Err(invalid("zero sample rate"));
    }
    Ok(rate)
}

fn is_pcm_extension(body: &[u8]) -> bool {
    let Some(extension) = body.get(16..) else {
        return false;
    };
    let [size_lo, size_hi, rest @ ..] = extension else {
        return false;
    };
    let size = usize::from(u16::from_le_bytes([*size_lo, *size_hi]));
    if size < 22 || rest.len() < size {
        return false;
    }
    let valid_bits = u16::from_le_bytes([rest[0], rest[1]]);
    valid_bits == 16 && rest[6..22] == PCM_SUBFORMAT
}

fn le_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn invalid(reason: &str) -> Error {
    Error::InvalidWav(reason.into())
}
