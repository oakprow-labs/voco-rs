use std::collections::{HashMap, HashSet};

use proptest::prelude::*;
use voco_core::{CancelTarget, Event, SpecId, TurnGate, TurnId};

fn event(turn: u64, seq: u64) -> Event<()> {
    Event::new(TurnId(turn), seq, ())
}

#[test]
fn first_cancel_reports_true_and_second_false() {
    let mut gate = TurnGate::new();
    let target = CancelTarget::Turn(TurnId(1));
    assert!(gate.cancel(target));
    assert!(!gate.cancel(target));
    assert!(gate.is_cancelled(target));
}

#[test]
fn double_cancel_keeps_the_turn_blocked() {
    let mut gate = TurnGate::new();
    gate.cancel(CancelTarget::Turn(TurnId(1)));
    gate.cancel(CancelTarget::Turn(TurnId(1)));
    assert!(!gate.admit(&event(1, 0)));
    assert!(!gate.admit(&event(1, 99)));
}

#[test]
fn nothing_is_cancelled_by_default() {
    let gate = TurnGate::new();
    assert!(!gate.is_cancelled(CancelTarget::Turn(TurnId(0))));
    assert!(!gate.is_cancelled(CancelTarget::Spec(SpecId(0))));
}

#[test]
fn events_before_the_cancel_are_admitted() {
    let mut gate = TurnGate::new();
    assert!(gate.admit(&event(1, 0)));
    assert!(gate.admit(&event(1, 1)));
}

#[test]
fn events_after_the_cancel_are_dropped() {
    let mut gate = TurnGate::new();
    assert!(gate.admit(&event(1, 0)));
    gate.cancel(CancelTarget::Turn(TurnId(1)));
    assert!(!gate.admit(&event(1, 1)));
}

#[test]
fn cancel_before_any_event_drops_the_first_event() {
    let mut gate = TurnGate::new();
    gate.cancel(CancelTarget::Turn(TurnId(1)));
    assert!(!gate.admit(&event(1, 0)));
}

#[test]
fn cancel_leaves_other_turns_alone() {
    let mut gate = TurnGate::new();
    gate.cancel(CancelTarget::Turn(TurnId(1)));
    assert!(gate.admit(&event(2, 0)));
    assert!(!gate.is_cancelled(CancelTarget::Turn(TurnId(2))));
}

#[test]
fn cancelling_a_spec_does_not_cancel_a_turn_with_the_same_number() {
    let mut gate = TurnGate::new();
    assert!(gate.cancel(CancelTarget::Spec(SpecId(1))));
    assert!(gate.is_cancelled(CancelTarget::Spec(SpecId(1))));
    assert!(!gate.is_cancelled(CancelTarget::Turn(TurnId(1))));
    assert!(gate.admit(&event(1, 0)));
}

#[test]
fn stale_and_duplicate_seq_are_dropped() {
    let mut gate = TurnGate::new();
    assert!(gate.admit(&event(1, 3)));
    assert!(!gate.admit(&event(1, 3)));
    assert!(!gate.admit(&event(1, 2)));
    assert!(gate.admit(&event(1, 4)));
}

#[test]
fn first_event_of_a_turn_may_have_any_seq() {
    let mut gate = TurnGate::new();
    assert!(gate.admit(&event(1, 5)));
    assert!(gate.admit(&event(2, 0)));
}

#[test]
fn seq_zero_is_admitted_exactly_once() {
    let mut gate = TurnGate::new();
    assert!(gate.admit(&event(1, 0)));
    assert!(!gate.admit(&event(1, 0)));
}

#[derive(Clone, Debug)]
enum Op {
    Emit { turn: u64, seq: u64 },
    Cancel { turn: u64 },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (0u64..3, 0u64..8).prop_map(|(turn, seq)| Op::Emit { turn, seq }),
        1 => (0u64..3).prop_map(|turn| Op::Cancel { turn }),
    ]
}

proptest! {
    #[test]
    fn no_event_of_a_cancelled_turn_is_admitted(ops in proptest::collection::vec(op(), 0..96)) {
        let mut gate = TurnGate::new();
        let mut cancelled = HashSet::new();
        let mut highest: HashMap<u64, u64> = HashMap::new();
        for op in ops {
            match op {
                Op::Cancel { turn } => {
                    let first = cancelled.insert(turn);
                    prop_assert_eq!(gate.cancel(CancelTarget::Turn(TurnId(turn))), first);
                }
                Op::Emit { turn, seq } => {
                    let admitted = gate.admit(&event(turn, seq));
                    if cancelled.contains(&turn) {
                        prop_assert!(!admitted);
                    }
                    if admitted {
                        let previous = highest.insert(turn, seq);
                        prop_assert!(previous.is_none_or(|p| seq > p));
                    }
                }
            }
        }
    }
}
