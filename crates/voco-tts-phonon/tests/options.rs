use voco_tts_phonon::PhononOptions;

#[test]
fn the_default_temperature_is_the_one_the_voice_was_checked_at() {
    assert_eq!(PhononOptions::default().temperature, 0.3);
}

#[test]
fn the_setter_changes_the_temperature() {
    let options = PhononOptions::default().with_temperature(0.7);
    assert_eq!(options.temperature, 0.7);
}
