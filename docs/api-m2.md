# M2 API note: event bus, turn manager, cancellation

Status: M2, test-author draft. Spec sections 3.5, 3.6 and 3.8 give the states, the cancel flow and the `turn_id`/`seq` rules; M2's acceptance (section 8) is: after a cancel, no frame from the cancelled `turn_id` is emitted, even with reordered late events. Everything marked "chosen in M2" is a name or shape the spec did not give. voco-rs is unpublished, so each is cheap to rename. M1 names (`TurnId`, `SpecId`, `Event<T>`, `CancelTarget`, `CancelToken`, `Error`) are reused unchanged.

## Named by the spec

`Listening`, `UserSpeaking`, `Speculating`, `AgentSpeaking`, `AgentPaused` (3.5); `turn_id`, `spec_id`, `seq` monotonic per turn, `Cancel{turn_id or spec_id}`, late events of a cancelled id ignored (3.8).

## Chosen in M2

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Bus | `EventBus`: `new()`, `emit<T>(&mut self, TurnId, T) -> Event<T>`; seq starts at 0 and rises by 1 per turn, independently per turn | A channel-based bus on tokio broadcast: spec section 5 keeps the traits tokio-free, and the stamping rule is what M2 must pin down. Channels can wrap it later. |
| Cancel filter | `TurnGate`: `new()`, `cancel(CancelTarget) -> bool` (true only the first time), `is_cancelled(CancelTarget) -> bool`, `admit<T>(&mut self, &Event<T>) -> bool` | Checking a `CancelToken` in each stage: a late event already in flight would still pass (spec 3.8). |
| Stale rule | `admit` is false for a cancelled turn, and for a `seq` not above the highest admitted for that turn (duplicates and reordered late events); the first event of a turn may have any seq | Admitting any seq of a live turn: reordering would break "monotonic per turn". |
| Turn manager | `TurnManager`: `new()`, `state() -> TurnState`, `current_turn() -> Option<TurnId>`, `handle(TurnSignal) -> Result<Vec<TurnAction>, Error>`, `admit<T>(&mut self, &Event<T>) -> bool`, `cancel_token() -> CancelToken` | A manager that drives the stages itself: needs the async engine (later milestone); a pure state machine is testable now. |
| States | `TurnState { Listening, UserSpeaking, Speculating, AgentSpeaking, AgentPaused }`, `#[non_exhaustive]`, `Copy` | none; names from 3.5 |
| Signals | `TurnSignal { SpeechStarted, StablePartial, EndOfTurn, AgentFinished, BackchannelOrNoise, InterruptionConfirmed }`, `#[non_exhaustive]` | Reusing `SttEvent`: it lacks classifier and playback outcomes, and the manager must not parse transcripts yet. |
| Actions | `TurnAction { StartTurn(TurnId), StartSpeculation(SpecId), Cancel(CancelTarget), PausePlayback, ResumePlayback, FlushPlayback }`, `#[non_exhaustive]` | Callbacks: harder to test and to order. |
| Illegal signal | `Error::InvalidTransition(String)` (new variant of the M1 `Error`), state unchanged | A new error type: more public names; `Error` is already `#[non_exhaustive]`. |
| Ids | The manager allocates `TurnId(0)`, `TurnId(1)` ... and `SpecId(0)` ... in order | Caller-supplied ids: a caller could reuse one and un-cancel a turn. |
| Token | `cancel_token()` is the token of the current turn; it is cancelled when that turn is cancelled; a new turn gets a new token | One shared token: cancelling one turn would stop all. |

## Transition table (section 3.5, 3.6)

| From | Signal | To | Actions |
|---|---|---|---|
| Listening | SpeechStarted | UserSpeaking | StartTurn(new) |
| UserSpeaking | StablePartial | Speculating | StartSpeculation(new spec) |
| Speculating | SpeechStarted | UserSpeaking | Cancel(Spec(current)) |
| UserSpeaking, Speculating | EndOfTurn | AgentSpeaking | none (promote or restart is M8b) |
| AgentSpeaking | AgentFinished | Listening | none |
| AgentSpeaking | SpeechStarted | AgentPaused | PausePlayback |
| AgentPaused | BackchannelOrNoise | AgentSpeaking | ResumePlayback |
| AgentSpeaking, AgentPaused | InterruptionConfirmed | UserSpeaking | Cancel(Turn(old)), FlushPlayback, StartTurn(new) |

Any other pair is `Error::InvalidTransition`. The manager applies each `Cancel` to its own gate and token before returning, so `admit` of a late event of the old turn is already false. A second `InterruptionConfirmed` for the same turn is invalid (the state is already `UserSpeaking`) and cancels nothing twice. `TurnGate::cancel` of an already cancelled target returns false and changes nothing.

## Dependencies

New dev-dependency only: `proptest` 1.12.0, MIT OR Apache-2.0, https://crates.io/crates/proptest (checked on crates.io 2026-12-15; rust-version 1.88). Used with `default-features = false, features = ["std"]`. Nothing new in `[dependencies]`.

`current_turn()` is `None` while `Listening`, including after `AgentFinished`, and the turn's id in every other state. Rejected: keeping the finished turn's id, which would read as a live turn. Revisit if the engine needs the finished turn's id.

Seq is monotonic per turn within one stream: each stage numbers its own output from 0, as in M1. So a `TurnGate` (and `TurnManager::admit`) filters one stream; STT, Mid and TTS output each need their own gate. Rejected: one gate over all streams, which would drop a later stage's events as stale; and restamping every event on a shared bus, which needs the engine (M3 onwards).

Not in M2: the timeout resume of section 3.6 step 5 (an interruption confirmed but no words within a timeout resumes from the unplayed text). It needs the chunker and playback position, so it comes with M7/M8 (done in M8, see api-m8.md).
