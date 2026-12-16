use voco_core::{CancelToken, Capabilities};

#[test]
fn capabilities_default_declares_nothing() {
    let caps = Capabilities::default();
    assert!(!caps.takes_text && !caps.takes_audio);
    assert!(!caps.emits_text && !caps.emits_audio);
    assert!(!caps.can_speculate && !caps.native_turn_taking && !caps.needs_gpu);
    assert!(caps.sample_rates.is_empty());
}

#[test]
fn capabilities_setters_set_one_field_each() {
    let caps = Capabilities::default()
        .takes_text(true)
        .emits_audio(true)
        .sample_rates(vec![16_000, 24_000]);
    assert!(caps.takes_text && caps.emits_audio);
    assert!(!caps.takes_audio && !caps.emits_text);
    assert_eq!(caps.sample_rates, vec![16_000, 24_000]);
    let caps = caps.takes_text(false);
    assert!(!caps.takes_text);
}

#[test]
fn cancel_token_starts_clear_and_clones_share_state() {
    let token = CancelToken::new();
    let clone = token.clone();
    assert!(!token.is_cancelled());
    clone.cancel();
    assert!(token.is_cancelled());
    assert!(clone.is_cancelled());
}

#[test]
fn cancel_is_idempotent() {
    let token = CancelToken::new();
    token.cancel();
    token.cancel();
    assert!(token.is_cancelled());
}
