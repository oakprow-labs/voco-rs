# Manual validation

Checks that need real sound hardware or a person, run by hand on GP's Mac on a
validation day. GP deferred M3's hardware check to such a day on 2026-12-15:
"push for later - do what you can with what is there, any manual testing and
stuff, plan for a set day to validate stuff, maybe hold feature from dev or
main". The check is **not done yet and no date is set**; GP sets the date.

The hardware loopback test itself is still tentative: on 2026-12-15 GP noted
on #25 that the real test and this plan are still to be decided, so the steps
below may change. 0.1.0 and 0.2.0 were released with the hardware check
deferred.

Until the day, the automated fake-device tests stand in for the hardware
check, and the `cpal` feature stays off by default and marked experimental
([known-limits.md](known-limits.md)).

## Before you start

You need a Mac with the stable Rust toolchain, wired headphones and a
microphone (the built-in one is fine). Nothing else is installed. On Linux the
`cpal` feature also needs the ALSA development package (`libasound2-dev`).

1. Check out the commit under test and note it:
   `git fetch origin && git checkout origin/gpullela/dev && git rev-parse HEAD`.
2. Put on the headphones. With speakers, the microphone hears its own output
   and the loop feeds back.
3. In System Settings, Sound, pick the output and input devices to test. Note
   their names. In Audio MIDI Setup, note their sample rates.
4. The first run asks for microphone access for the terminal: allow it
   (System Settings, Privacy & Security, Microphone).
5. Record the machine: `sw_vers`, `sysctl -n hw.model`, `rustc -V`.

## M3. Audio engine on real devices

M3's acceptance check (spec section 8): "loopback recording shows no underruns
over 10 minutes; counter matches samples played within one buffer".

The `loopback` example runs that check. It opens the default devices, reads
the microphone through the engine's 16 kHz capture queue, resamples back to the
device rate and plays it into the headphones, for the time given. It counts the
frames the device's output callback asked for in a wrapper around the device,
next to the playback buffer's `played_frames()` counter, and reports the
largest gap between the two. It also reports how far the frames the device
asked for are from elapsed time multiplied by the sample rate, in parts per
million. It prints a line a minute and a report at the end, and exits 0 on PASS,
1 on FAIL and 2 on an error.

### Step 1. Device tests

```bash
cargo test -p voco-audio --features cpal -- --nocapture
```

Pass: every test passes and no line starts with `skipping:`. A `skipping:`
line means no device could be opened or started: fix the device or the
permission and run again.

### Step 2. The same check on the fake device

```bash
cargo run --release -p voco-audio --example loopback -- --device fake
```

Pass: `result: PASS`. This only shows that the example itself works on this
machine.

### Step 3. Ten minutes on the real devices (the acceptance check)

```bash
cargo run --release -p voco-audio --features cpal --example loopback -- --device cpal --seconds 600 | tee m3-loopback-480.txt
```

Speak now and then during the run: you hear yourself in the headphones with a
short delay. Note any click, dropout or distortion you hear, and the minute it
happened (the minute lines go to the terminal).

Then once more with 512-frame buffers, the usual macOS size:

```bash
cargo run --release -p voco-audio --features cpal --example loopback -- --device cpal --seconds 600 --buffer 512 | tee m3-loopback-512.txt
```

Pass, for each run, all of these in the report:

| Line | Pass when |
|---|---|
| `seconds` | 600.0 or more |
| `underruns` | 0 |
| `capture_dropped` | 0 |
| `pushed_short` | 0 |
| `stream_errors` | 0 |
| `worst_counter_gap` | at most `largest_callback_frames` |
| `result` | `PASS` |

and you heard no click or dropout. `rate_offset_ppm` does not gate the result:
record it. A value far from zero (in the thousands) means the device runs at a
different rate from the one it reported.

Two points for GP to confirm on the day, since the spec does not settle them:

- "Within one buffer" is read as one device callback, `largest_callback_frames`.
  If the device ignores the requested size, that line differs from
  `buffer_frames`: record both. The stricter reading would compare against
  `buffer_frames`.
- The counter gap is not an independent check. The wrapper and the playback
  buffer count in the same output callback, so the two differ only when a
  render comes up short, which is already an underrun, or by one callback when
  the report reads them mid-callback. The line mostly restates `underruns: 0`.
  The independent numbers are `rate_offset_ppm` (against the wall clock) and,
  optionally, a recording of the headphone output (a second machine, or an
  audio interface looping output to input) compared with what was pushed. GP
  decides whether the recording is part of the check.

### Step 4. Device change (expected to fail, recorded only)

Start step 3 again with `--seconds 120`, and after about a minute switch the
output device in System Settings (for example to the Mac's speakers with the
volume at zero, or to Bluetooth headphones). Record what happens: the report
(especially `stream_errors` and `result`), whether sound moved to the new
device, and whether the run kept going. This is not part of the acceptance
check; what macOS does here is not known yet.

### Step 5. Under load (optional)

Run step 3 once more while the machine is busy (a browser with video and a
`cargo build --release` of another project). Record the report as for step 3.

## Later milestones that need hardware or a person

These are not runnable yet. Their steps are added here when the milestone
lands; until then each line only says what the day will need.

- **M4a and M4b, owner's Mac run.** The spec asks for the real-clip checks as a
  documented command on the owner's Mac with the nightly job's report format.
  Waits on M4b's clips.
- **M6, first backends.** A spoken half-duplex conversation through the CLI.
- **M6a, demo app.** The app starts on the Mac, shows a live transcript and
  plays an answer.
- **M7, full duplex.** Barge-in with speakers rather than headphones, to hear
  the echo canceller at work.
- **M9, latency.** p50 and p90 of the section 4 stages on named hardware, from
  [`voco bench`](cli.md#measure-how-fast-it-answers).
- **M10, WebSocket.** A browser or script client holds a conversation.

## Reporting the results

For each step: the date, the commit, the machine lines from "Before you
start", the device names and rates, the report files (`m3-loopback-*.txt`),
what you heard, and PASS or FAIL. Hand them to the agent (paste them into the
session, or leave the files in the checkout and say where); nothing needs to be
formatted. The agent opens the follow-up PR with them.

- All of step 1 and step 3 pass: M3's hardware check is met. A follow-up PR
  records the results in `docs/adr/`, ticks M3 in `docs/plan.md`, and
  drops "experimental" from the `cpal` feature. Whether `cpal` then becomes a
  default feature is GP's call.
- Any of them fails: M3 stays open, `cpal` stays experimental and off by
  default, and the failure is filed as an issue with the report attached.
