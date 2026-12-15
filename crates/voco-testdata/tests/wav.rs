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
