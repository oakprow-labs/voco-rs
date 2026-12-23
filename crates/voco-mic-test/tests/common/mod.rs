#![allow(dead_code)]

/// A steady tone. Its level in dB is that of `amplitude`, less 3 dB.
pub fn tone(rate: u32, seconds: f32, amplitude: f32) -> Vec<f32> {
    let step = std::f32::consts::TAU * 200.0 / rate as f32;
    (0..(rate as f32 * seconds).round() as usize)
        .map(|n| amplitude * (n as f32 * step).sin())
        .collect()
}

/// A spoken line, as far as the checks can tell: a loud middle with a quiet room around it.
pub fn spoken(rate: u32) -> Vec<f32> {
    let room = tone(rate, 0.5, 0.001);
    [&room[..], &tone(rate, 1.0, 0.2), &room].concat()
}
