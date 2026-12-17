use voco_testdata::{Audio, Error, read_wav, write_wav};

fn header(channels: u16, rate: u32, bits: u16, format: u16, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(b"RIFF");
    v.extend((36 + data.len() as u32).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(format.to_le_bytes());
    v.extend(channels.to_le_bytes());
    v.extend(rate.to_le_bytes());
    v.extend((rate * u32::from(channels) * u32::from(bits) / 8).to_le_bytes());
    v.extend((channels * bits / 8).to_le_bytes());
    v.extend(bits.to_le_bytes());
    v.extend(b"data");
    v.extend((data.len() as u32).to_le_bytes());
    v.extend(data);
    v
}

#[test]
fn round_trip_is_within_one_pcm_step() {
    let samples = vec![0.0, 0.5, -0.5, 0.999, -1.0, 0.25];
    let audio = Audio {
        sample_rate: 16_000,
        samples: samples.clone(),
    };
    let back = read_wav(&write_wav(&audio)).expect("reads");
    assert_eq!(back.sample_rate, 16_000);
    assert_eq!(back.samples.len(), samples.len());
    for (a, b) in samples.iter().zip(&back.samples) {
        assert!((a - b).abs() <= 1.0 / 32768.0, "{a} vs {b}");
    }
}

#[test]
fn written_file_is_a_44_byte_header_plus_two_bytes_per_sample() {
    let audio = Audio {
        sample_rate: 8_000,
        samples: vec![0.0; 10],
    };
    let bytes = write_wav(&audio);
    assert_eq!(bytes.len(), 44 + 20);
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
}

#[test]
fn full_scale_values_are_clamped_not_wrapped() {
    let audio = Audio {
        sample_rate: 16_000,
        samples: vec![2.0, -2.0],
    };
    let back = read_wav(&write_wav(&audio)).expect("reads");
    assert!(back.samples[0] > 0.99);
    assert!(back.samples[1] < -0.99);
}

#[test]
fn reads_a_handwritten_pcm16_mono_file() {
    let bytes = header(1, 16_000, 16, 1, &[0x00, 0x40, 0x00, 0xc0]);
    let audio = read_wav(&bytes).expect("reads");
    assert_eq!(audio.samples, vec![0.5, -0.5]);
}

#[test]
fn refuses_stereo() {
    let bytes = header(2, 16_000, 16, 1, &[0; 8]);
    assert!(matches!(read_wav(&bytes), Err(Error::InvalidWav(_))));
}

#[test]
fn refuses_8_bit_and_float_formats() {
    assert!(matches!(
        read_wav(&header(1, 16_000, 8, 1, &[0; 4])),
        Err(Error::InvalidWav(_))
    ));
    assert!(matches!(
        read_wav(&header(1, 16_000, 32, 3, &[0; 4])),
        Err(Error::InvalidWav(_))
    ));
}

#[test]
fn refuses_truncated_and_foreign_input() {
    let good = header(1, 16_000, 16, 1, &[0; 8]);
    assert!(matches!(read_wav(&good[..30]), Err(Error::InvalidWav(_))));
    assert!(matches!(
        read_wav(&good[..good.len() - 1]),
        Err(Error::InvalidWav(_))
    ));
    assert!(matches!(
        read_wav(b"not a wav file at all, but long enough......"),
        Err(Error::InvalidWav(_))
    ));
    assert!(matches!(read_wav(b""), Err(Error::InvalidWav(_))));
}

const PCM_GUID: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];
const FLOAT_GUID: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

struct Extensible {
    channels: u16,
    bits: u16,
    cb_size: u16,
    valid_bits: u16,
    guid: [u8; 16],
    fmt_len: usize,
}

impl Extensible {
    fn mono16() -> Self {
        Self {
            channels: 1,
            bits: 16,
            cb_size: 22,
            valid_bits: 16,
            guid: PCM_GUID,
            fmt_len: 40,
        }
    }

    fn file(&self, data: &[u8]) -> Vec<u8> {
        let rate = 16_000u32;
        let mut fmt = Vec::new();
        fmt.extend(0xfffeu16.to_le_bytes());
        fmt.extend(self.channels.to_le_bytes());
        fmt.extend(rate.to_le_bytes());
        fmt.extend((rate * u32::from(self.channels) * u32::from(self.bits) / 8).to_le_bytes());
        fmt.extend((self.channels * self.bits / 8).to_le_bytes());
        fmt.extend(self.bits.to_le_bytes());
        fmt.extend(self.cb_size.to_le_bytes());
        fmt.extend(self.valid_bits.to_le_bytes());
        fmt.extend(4u32.to_le_bytes());
        fmt.extend(self.guid);
        fmt.resize(self.fmt_len, 0);
        fmt.truncate(self.fmt_len);
        let mut v = Vec::new();
        v.extend(b"RIFF");
        v.extend((4 + 8 + fmt.len() as u32 + 8 + data.len() as u32).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend((fmt.len() as u32).to_le_bytes());
        v.extend(&fmt);
        v.extend(b"data");
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }
}

const SAMPLES: [u8; 4] = [0x00, 0x40, 0x00, 0xc0];

fn refused(extensible: &Extensible) -> bool {
    matches!(
        read_wav(&extensible.file(&SAMPLES)),
        Err(Error::InvalidWav(_))
    )
}

#[test]
fn an_extensible_mono_pcm16_file_reads_like_the_plain_one() {
    let plain = read_wav(&header(1, 16_000, 16, 1, &SAMPLES)).expect("plain reads");
    let extensible = read_wav(&Extensible::mono16().file(&SAMPLES)).expect("extensible reads");
    assert_eq!(extensible, plain);
    assert_eq!(extensible.samples, vec![0.5, -0.5]);
}

#[test]
fn an_extension_longer_than_22_bytes_is_accepted_when_present() {
    let long = Extensible {
        cb_size: 24,
        fmt_len: 42,
        ..Extensible::mono16()
    };
    assert!(read_wav(&long.file(&SAMPLES)).is_ok());
}

#[test]
fn refuses_an_extensible_file_that_is_not_mono_pcm16() {
    assert!(refused(&Extensible {
        guid: FLOAT_GUID,
        ..Extensible::mono16()
    }));
    assert!(refused(&Extensible {
        channels: 2,
        ..Extensible::mono16()
    }));
    assert!(refused(&Extensible {
        bits: 24,
        valid_bits: 24,
        ..Extensible::mono16()
    }));
}

#[test]
fn refuses_an_extensible_file_with_valid_bits_other_than_16() {
    for valid_bits in [0, 12, 15, 17, 24] {
        assert!(
            refused(&Extensible {
                valid_bits,
                ..Extensible::mono16()
            }),
            "valid bits {valid_bits}"
        );
    }
}

#[test]
fn refuses_a_truncated_extensible_extension() {
    assert!(refused(&Extensible {
        cb_size: 21,
        ..Extensible::mono16()
    }));
    assert!(refused(&Extensible {
        cb_size: 0,
        ..Extensible::mono16()
    }));
    assert!(refused(&Extensible {
        fmt_len: 39,
        ..Extensible::mono16()
    }));
    assert!(refused(&Extensible {
        fmt_len: 18,
        ..Extensible::mono16()
    }));
    assert!(refused(&Extensible {
        cb_size: 23,
        ..Extensible::mono16()
    }));
}
