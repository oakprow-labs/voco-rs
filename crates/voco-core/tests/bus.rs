use std::collections::HashMap;

use proptest::prelude::*;
use voco_core::{EventBus, TurnId};

#[test]
fn seq_starts_at_zero_and_rises_by_one() {
    let mut bus = EventBus::new();
    let seqs: Vec<u64> = (0..4).map(|_| bus.emit(TurnId(1), ()).seq).collect();
    assert_eq!(seqs, [0, 1, 2, 3]);
}

#[test]
fn emit_keeps_turn_id_and_payload() {
    let mut bus = EventBus::new();
    let event = bus.emit(TurnId(9), "payload");
    assert_eq!(event.turn_id, TurnId(9));
    assert_eq!(event.kind, "payload");
}

#[test]
fn turns_are_numbered_independently() {
    let mut bus = EventBus::new();
    assert_eq!(bus.emit(TurnId(1), ()).seq, 0);
    assert_eq!(bus.emit(TurnId(1), ()).seq, 1);
    assert_eq!(bus.emit(TurnId(2), ()).seq, 0);
    assert_eq!(bus.emit(TurnId(1), ()).seq, 2);
    assert_eq!(bus.emit(TurnId(2), ()).seq, 1);
}

proptest! {
    #[test]
    fn seq_is_monotonic_per_turn(turns in proptest::collection::vec(0u64..4, 0..64)) {
        let mut bus = EventBus::new();
        let mut seen: HashMap<u64, Vec<u64>> = HashMap::new();
        for turn in turns {
            let event = bus.emit(TurnId(turn), ());
            seen.entry(turn).or_default().push(event.seq);
        }
        for seqs in seen.values() {
            let expected: Vec<u64> = (0..seqs.len() as u64).collect();
            prop_assert_eq!(seqs, &expected);
        }
    }
}
