# Contributing

Thank you for your interest in voco-rs.

For now, pull requests are only accepted from repository collaborators. Pull
requests from anyone else will be closed without review.

Every contributor other than the project owner must agree to the
[Contributor License Agreement](CLA.md) before a contribution can be merged.

The design and milestone plan are in [docs/spec.md](docs/spec.md).

Before you open a pull request, run the checks CI runs:

```bash
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo deny check licenses bans sources
```

Dependencies must be under a licence that `deny.toml` allows (MIT, Apache-2.0,
BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0), and should be few.
