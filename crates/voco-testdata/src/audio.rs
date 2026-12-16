use crate::Error;

const HEADER_LEN: usize = 44;

#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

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

fn parse_fmt(body: &[u8]) -> Result<u32, Error> {
    if body.len() < 16 {
        return Err(invalid("short fmt chunk"));
    }
    let tag = u16::from_le_bytes([body[0], body[1]]);
    let channels = u16::from_le_bytes([body[2], body[3]]);
    let rate = le_u32(&body[4..]);
    let bits = u16::from_le_bytes([body[14], body[15]]);
    if tag != 1 || channels != 1 || bits != 16 {
        return Err(invalid("only PCM16 mono is supported"));
    }
    if rate == 0 {
        return Err(invalid("zero sample rate"));
    }
    Ok(rate)
}

fn le_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn invalid(reason: &str) -> Error {
    Error::InvalidWav(reason.into())
}
