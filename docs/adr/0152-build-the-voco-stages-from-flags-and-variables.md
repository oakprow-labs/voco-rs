# 152. Build the voco stages from flags and variables

Status: proposed, 2026-12-24.

## Context

`voco talk` held its conversation over stand-ins only ([ADR 0149](0149-voco-command-over-recorded-files.md)). It now uses the provisional speech backends ([ADR 0142](0142-run-phonon-with-the-ptts-crate.md), [ADR 0144](0144-run-wenet-with-rten.md)) and an OpenAI-compatible server. The program has to find the model files, handle a secret, and tell the user when a setting that it does not change makes the models slow.

## Decision

- **Model directories come from `--stt-dir` and `--tts-dir`, or from `VOCO_STT_WENET_DIR` and `VOCO_PHONON_DIR`.** The flag wins, and an empty variable counts as not set. The backends' own tests already use these names.
- **The API key comes only from `VOCO_LLM_API_KEY`.** Space around it is removed, because a key read from a file often ends in a line break and a server repeats it without that space.
- **A key with a character outside printable ASCII is refused before the talk.** The HTTP library refuses such a header value, so the talk would otherwise fail only when the first turn is answered, with an error that does not name the key. A tab, which the library accepts, is refused too.
- **The key is replaced in the errors of the middle,** in a small wrapper around `OpenAiCompatMid`. A refused request shows the body of the answer, which may repeat what was sent.
- **`voco_cli::run` takes a function that looks up variables.** The tests then do not depend on the variables of the person who runs them, and need no `set_var`.
- **A model that is not given is replaced by its stand-in,** and the program says which. So CI can test two turns with a server and no model files.
- **Warnings, not refusals,** for a debug build, a build without AVX2 and an unset `RAYON_NUM_THREADS`. A value of 0 or one that is not a number also warns, because rayon then uses every core.
- **A server address that is not valid is refused before the talk,** with exit code 2, as the key is. `--llm-url` must start with `http://` or `https://`, and `OpenAiCompatMid::new` checks the rest with the parser of the HTTP library, which otherwise saw the address only when the first turn was answered. It also refuses an address without the name of a server, and a port that is not a number up to 65535: the library would use port 80 or 443 instead, and send the key there. The refusal does not repeat the address, which may hold a password.
- **The runtime is shut down without waiting.** A name lookup runs on a thread that cannot be stopped, and held the program open for 22.8 s at a time limit of 3 s. It now ends after 3.0 s.
- **The test with the real models uses the real clock and runs on request, in a release build only.** Phonon speaks the questions, so no recording is needed, and WeNet transcribes the replies back. In a debug build speech-to-text passes its limit of 5 s, so the test is skipped there.

## Rejected

- A flag for the key: other users of the machine can often read the arguments of a program.
- Showing only the status code of a refused request (author's own): it hides why the server refused.
- Checking the whole address in `voco-cli` (author's own): it would need the HTTP library as a direct dependency, or repeat its rules.
- Holding a reply back while it may be the start of the key (author's own): it delays every reply for a case that nobody has seen.
- Setting `RAYON_NUM_THREADS` from the program: `set_var` is unsafe in edition 2024, and the workspace forbids unsafe code.
- Starting the program again with `RAYON_NUM_THREADS` set (raised in review): it needs no unsafe code, but on Windows it leaves two processes, with Ctrl-C and the exit code to pass on, all for one setting.
- `rayon` as a direct dependency to set the width of its pool: a new dependency for one number.
- Reading the variables inside the library (author's own): the tests on the paused clock would load the real models on a machine that has the variables set.
- Requiring both models with `--llm-url` (author's own): the talk with a server could then not be tested in CI.
- tokio's paused clock for the tests with a server or real models: it jumps ahead while the program waits for the network or for another thread, so the limits end the turn.

## Consequences

- `voco-cli` depends on `voco-stt-wenet`. That backend is temporary, so the program must not go into a release before both checks of [ADR 0145](0145-wenet-is-temporary-and-stays-out-of-releases-for-now.md) are done: WeNet's licence is confirmed, and the owner's own microphone test looks good.
- The names of the three variables are costly to change once people have them in their shells and scripts.
- `voco-mid-anthropic`, which `voco` does not use, still finds an address that is not valid only at its first request.
- A part of the key, the key in another spelling, or a key inside a reply is not hidden ([enhancements.md](../enhancements.md), "Command line").
- No real language model has been tried.
- Revisit: a server is found that repeats the key in another form; show only the status code, in `crates/voco-cli/src/backends.rs`. Cheap to change.
- Revisit: users have servers that need more than 15 s for their first text, the engine's default; add a flag for it, in `crates/voco-cli/src/args.rs`. Cheap to change.
- Revisit: users overlook the warning about the threads; start the program again with the variable set, in `crates/voco-cli/src/main.rs`. Cheap to change.
- Revisit: another speech-to-text backend replaces WeNet; the backend is named only in `backends.rs`, but the variable `VOCO_STT_WENET_DIR` carries its name and would need a successor.

## Sources

- [rayon: `RAYON_NUM_THREADS`](https://docs.rs/rayon-core/1.13.0/rayon_core/struct.ThreadPoolBuilder.html#method.num_threads)
- [`std::env::set_var`](https://doc.rust-lang.org/std/env/fn.set_var.html)
- [http: `HeaderValue::from_str`](https://docs.rs/http/1.6.0/http/header/struct.HeaderValue.html#method.from_str)
- [http: `Uri::port_u16`](https://docs.rs/http/1.6.0/http/uri/struct.Uri.html#method.port_u16)
- [tokio: `Runtime::shutdown_background`](https://docs.rs/tokio/latest/tokio/runtime/struct.Runtime.html#method.shutdown_background)
- [tokio: `time::pause`](https://docs.rs/tokio/latest/tokio/time/fn.pause.html)
- [tts-phonon.md](../tts-phonon.md), [stt-wenet.md](../stt-wenet.md), [cli.md](../cli.md)

Edit (2026-12-24): the rejected option "`rayon` as a direct dependency to set the width of its pool" would not have worked. The model does not compute on rayon's pool but on that of `xn`, the tensor crate under `ptts`, which only reads the same variable ([xn 0.2.16, threadpool.rs](https://docs.rs/crate/xn/0.2.16/source/src/threadpool.rs), [utils.rs](https://docs.rs/crate/xn/0.2.16/source/src/utils.rs)). [enhancements.md](../enhancements.md), "Command line", has an option that would.

Edit (2026-12-24): `voco-mid-anthropic` now checks its address in `AnthropicMid::new` too, with the same code. Before, it never found a port above 65535: it sent the request, and the key with it, to port 80 or 443. Both crates now also refuse an address with a user name, a password, a query or a fragment, and one with brackets that have no IPv6 address in them.
