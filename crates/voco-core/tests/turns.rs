use proptest::prelude::*;
use voco_core::{
    CancelTarget, Error, Event, SpecId, TurnAction, TurnId, TurnManager, TurnSignal, TurnState,
};

fn event(turn: u64, seq: u64) -> Event<()> {
    Event::new(TurnId(turn), seq, ())
}

fn user_turn_done(manager: &mut TurnManager) {
    assert!(manager.handle(TurnSignal::SpeechStarted).is_ok());
    assert!(manager.handle(TurnSignal::EndOfTurn).is_ok());
}

#[test]
fn starts_listening_with_no_turn() {
    let manager = TurnManager::new();
    assert_eq!(manager.state(), TurnState::Listening);
    assert_eq!(manager.current_turn(), None);
}

#[test]
fn speech_started_opens_turn_zero() {
    let mut manager = TurnManager::new();
    let actions = manager.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(actions, [TurnAction::StartTurn(TurnId(0))]);
    assert_eq!(manager.state(), TurnState::UserSpeaking);
    assert_eq!(manager.current_turn(), Some(TurnId(0)));
}

#[test]
fn stable_partial_starts_speculation_zero() {
    let mut manager = TurnManager::new();
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    let actions = manager.handle(TurnSignal::StablePartial).unwrap();
    assert_eq!(actions, [TurnAction::StartSpeculation(SpecId(0))]);
    assert_eq!(manager.state(), TurnState::Speculating);
}

#[test]
fn user_continuing_cancels_the_speculation_only() {
    let mut manager = TurnManager::new();
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    manager.handle(TurnSignal::StablePartial).unwrap();
    let actions = manager.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(actions, [TurnAction::Cancel(CancelTarget::Spec(SpecId(0)))]);
    assert_eq!(manager.state(), TurnState::UserSpeaking);
    assert_eq!(manager.current_turn(), Some(TurnId(0)));
    assert!(manager.admit(&event(0, 0)));
}

#[test]
fn second_speculation_gets_the_next_spec_id() {
    let mut manager = TurnManager::new();
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    manager.handle(TurnSignal::StablePartial).unwrap();
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    let actions = manager.handle(TurnSignal::StablePartial).unwrap();
    assert_eq!(actions, [TurnAction::StartSpeculation(SpecId(1))]);
}

#[test]
fn end_of_turn_without_speculation_hands_over_to_the_agent() {
    let mut manager = TurnManager::new();
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(manager.handle(TurnSignal::EndOfTurn).unwrap(), []);
    assert_eq!(manager.state(), TurnState::AgentSpeaking);
}

#[test]
fn end_of_turn_while_speculating_hands_over_to_the_agent() {
    let mut manager = TurnManager::new();
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    manager.handle(TurnSignal::StablePartial).unwrap();
    assert_eq!(manager.handle(TurnSignal::EndOfTurn).unwrap(), []);
    assert_eq!(manager.state(), TurnState::AgentSpeaking);
}

#[test]
fn agent_finishing_returns_to_listening() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    assert_eq!(manager.handle(TurnSignal::AgentFinished).unwrap(), []);
    assert_eq!(manager.state(), TurnState::Listening);
}

#[test]
fn next_user_turn_gets_the_next_turn_id() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    manager.handle(TurnSignal::AgentFinished).unwrap();
    let actions = manager.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(actions, [TurnAction::StartTurn(TurnId(1))]);
}

#[test]
fn speech_over_the_agent_pauses_playback() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    let actions = manager.handle(TurnSignal::SpeechStarted).unwrap();
    assert_eq!(actions, [TurnAction::PausePlayback]);
    assert_eq!(manager.state(), TurnState::AgentPaused);
    assert_eq!(manager.current_turn(), Some(TurnId(0)));
}

#[test]
fn backchannel_or_noise_resumes_the_same_turn() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    let actions = manager.handle(TurnSignal::BackchannelOrNoise).unwrap();
    assert_eq!(actions, [TurnAction::ResumePlayback]);
    assert_eq!(manager.state(), TurnState::AgentSpeaking);
    assert!(manager.admit(&event(0, 0)));
}

#[test]
fn confirmed_interruption_while_paused_cancels_flushes_and_opens_a_turn() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    let actions = manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    assert_eq!(
        actions,
        [
            TurnAction::Cancel(CancelTarget::Turn(TurnId(0))),
            TurnAction::FlushPlayback,
            TurnAction::StartTurn(TurnId(1)),
        ]
    );
    assert_eq!(manager.state(), TurnState::UserSpeaking);
    assert_eq!(manager.current_turn(), Some(TurnId(1)));
}

#[test]
fn confirmed_interruption_while_agent_speaks_has_the_same_actions() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    let actions = manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    assert_eq!(
        actions,
        [
            TurnAction::Cancel(CancelTarget::Turn(TurnId(0))),
            TurnAction::FlushPlayback,
            TurnAction::StartTurn(TurnId(1)),
        ]
    );
}

#[test]
fn second_interruption_for_the_same_turn_is_invalid_and_cancels_nothing() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    let result = manager.handle(TurnSignal::InterruptionConfirmed);
    assert!(matches!(result, Err(Error::InvalidTransition(_))));
    assert_eq!(manager.state(), TurnState::UserSpeaking);
    assert_eq!(manager.current_turn(), Some(TurnId(1)));
    assert!(manager.admit(&event(1, 0)));
}

#[test]
fn illegal_signals_leave_the_state_unchanged() {
    let illegal = [
        (TurnState::Listening, TurnSignal::StablePartial),
        (TurnState::Listening, TurnSignal::EndOfTurn),
        (TurnState::Listening, TurnSignal::AgentFinished),
        (TurnState::Listening, TurnSignal::BackchannelOrNoise),
        (TurnState::Listening, TurnSignal::InterruptionConfirmed),
        (TurnState::UserSpeaking, TurnSignal::AgentFinished),
        (TurnState::UserSpeaking, TurnSignal::BackchannelOrNoise),
        (TurnState::UserSpeaking, TurnSignal::InterruptionConfirmed),
        (TurnState::AgentSpeaking, TurnSignal::StablePartial),
        (TurnState::AgentSpeaking, TurnSignal::EndOfTurn),
        (TurnState::AgentSpeaking, TurnSignal::BackchannelOrNoise),
        (TurnState::AgentPaused, TurnSignal::AgentFinished),
        (TurnState::AgentPaused, TurnSignal::EndOfTurn),
    ];
    for (state, signal) in illegal {
        let mut manager = manager_in(state);
        assert!(
            matches!(manager.handle(signal), Err(Error::InvalidTransition(_))),
            "{signal:?} in {state:?}"
        );
        assert_eq!(manager.state(), state, "{signal:?} in {state:?}");
    }
}

fn manager_in(state: TurnState) -> TurnManager {
    let mut manager = TurnManager::new();
    let path: &[TurnSignal] = match state {
        TurnState::Listening => &[],
        TurnState::UserSpeaking => &[TurnSignal::SpeechStarted],
        TurnState::Speculating => &[TurnSignal::SpeechStarted, TurnSignal::StablePartial],
        TurnState::AgentSpeaking => &[TurnSignal::SpeechStarted, TurnSignal::EndOfTurn],
        TurnState::AgentPaused => &[
            TurnSignal::SpeechStarted,
            TurnSignal::EndOfTurn,
            TurnSignal::SpeechStarted,
        ],
        _ => &[],
    };
    for signal in path {
        assert!(manager.handle(*signal).is_ok());
    }
    assert_eq!(manager.state(), state);
    manager
}

#[test]
fn interruption_cancels_the_old_token_and_hands_out_a_fresh_one() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    let old = manager.cancel_token();
    assert!(!old.is_cancelled());
    manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    assert!(old.is_cancelled());
    assert!(!manager.cancel_token().is_cancelled());
}

#[test]
fn backchannel_leaves_the_token_alone() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    let token = manager.cancel_token();
    manager.handle(TurnSignal::SpeechStarted).unwrap();
    manager.handle(TurnSignal::BackchannelOrNoise).unwrap();
    assert!(!token.is_cancelled());
}

#[test]
fn barge_in_at_the_first_event_drops_every_later_event() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    assert!(manager.admit(&event(0, 0)));
    manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    for seq in 1..5 {
        assert!(!manager.admit(&event(0, seq)), "seq {seq}");
    }
    assert!(manager.admit(&event(1, 0)));
}

#[test]
fn barge_in_before_the_first_event_drops_it() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    assert!(!manager.admit(&event(0, 0)));
}

#[test]
fn barge_in_after_the_last_event_still_drops_a_late_duplicate() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    for seq in 0..4 {
        assert!(manager.admit(&event(0, seq)));
    }
    manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    assert!(!manager.admit(&event(0, 3)));
    assert!(!manager.admit(&event(0, 4)));
}

#[test]
fn new_turn_events_flow_while_old_late_events_are_dropped() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    manager.admit(&event(0, 0));
    manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    assert!(manager.admit(&event(1, 0)));
    assert!(!manager.admit(&event(0, 1)));
    assert!(manager.admit(&event(1, 1)));
    assert!(!manager.admit(&event(1, 1)));
}

#[test]
fn stale_turn_id_after_a_cancel_is_dropped_whatever_the_seq() {
    let mut manager = TurnManager::new();
    user_turn_done(&mut manager);
    manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
    for seq in [0, 1, u64::MAX] {
        assert!(!manager.admit(&event(0, seq)));
    }
}

proptest! {
    #[test]
    fn reordered_late_events_never_pass_after_a_barge_in(
        cut in 0usize..=8,
        order in Just((0u64..8).collect::<Vec<_>>()).prop_shuffle(),
        fresh in Just((0u64..8).collect::<Vec<_>>()).prop_shuffle(),
    ) {
        let mut manager = TurnManager::new();
        user_turn_done(&mut manager);
        let (before, after) = order.split_at(cut);
        for seq in before {
            manager.admit(&event(0, *seq));
        }
        manager.handle(TurnSignal::InterruptionConfirmed).unwrap();
        for seq in after {
            prop_assert!(!manager.admit(&event(0, *seq)));
        }
        let mut last = None;
        for seq in fresh {
            if manager.admit(&event(1, seq)) {
                prop_assert!(last.is_none_or(|l| seq > l));
                last = Some(seq);
            }
        }
    }
}
