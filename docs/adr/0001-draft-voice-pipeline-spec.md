## PR #1 — 2026-12-15

Chosen: the spec as a draft in `docs/spec.md`: one event bus with explicit Interrupt and Flush events, AEC with a far-end tap, VAD kept apart from end-of-turn detection, and a played-frame counter so history keeps only what the user heard. Component picks are ranked most capable, then cost, then open source, then permissive licence. Excluded for licence: Piper (current) and espeak-ng (GPL-3.0), and the LiveKit turn-detector model (usable only with LiveKit Agents). The p50 under 800 ms latency goal is our own proposal, marked unmeasured. Rejected alternatives are given in spec sections 2 and 6, not repeated here.

Sources: [PR #1](https://github.com/oakprow-labs/voco-rs/pull/1); [spec.md](../spec.md) sections 3, 4, 6 and 6.6 (licence flags); Stivers et al. 2009 for the turn-gap figures, as cited in spec section 4.
