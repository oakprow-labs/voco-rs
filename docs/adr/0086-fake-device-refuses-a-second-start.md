## PR #86 — 2026-12-17

Chosen: the recommended option of each of three `docs/enhancements.md` entries, all in `crates/voco-audio/src/fake.rs`.

1. `FakeDevice::start` refuses a second call with `AudioError::Device("device already started")`, the message `CpalDevice` uses (`crates/voco-audio/src/cpal_device.rs:119`). Rejected (from the entry): resuming at the tick after the last one fired. Refusing keeps the fake and the real device alike, and a restart has no use case yet.
2. `output()` counts ended ticks from the tick of `start` (new field `first_tick`), because the recording holds only ticks since `start` (`fake.rs`, `start`). Rejected (from the entry): refusing `start` when the clock is not at zero. A test that advances the clock first is legitimate.
3. The unwritten-sample marker is the quiet NaN with bits `0x7FC0_0001`, compared with `to_bits`, so NaN audio (`f32::NAN`, `-f32::NAN`, `0.0/0.0`) is counted and recorded as audio. Rejected (from the entry): a per-sample written flag, which needs a wrapper around the callback's buffer. Rejected (author's own): a signalling NaN as marker, since moving an f32 through some x87 paths quiets it, which would change the bits.
   Limit: a callback that writes the marker's exact bits, or does arithmetic that propagates it, is still read as padding. It is documented on `FakeDevice` and tested inline.

Revisit: if a test must play that exact NaN payload, wrap the callback buffer and track writes per sample; the change is private to `fake.rs`.

Sources: `docs/enhancements.md` entries "`FakeDevice` restarted on a tick boundary plays a tick twice", "`FakeDevice::output()` includes an unfinished tick when started late", "`FakeDevice` reads a NaN sample as padding" (removed by this PR); `crates/voco-audio/src/cpal_device.rs:119`; `crates/voco-audio/src/fake.rs` (`start`, `output`, `fire_tick`). No external source: the marker payload and the quieting concern are the author's own choices.
