# Cargo-fuzz target: arbitrary-encoded bot operations

This directory is an excluded standalone package (`[workspace]` in
`fuzz/Cargo.toml`) so `libfuzzer-sys` never enters the main crate's
default dependency graph or CI builds.

## Prerequisites

- `cargo install cargo-fuzz` (or use the ng/rustup toolchain; see the
  cargo-fuzz book for the nightly requirement)
- Nightly Rust: `rustup toolchain install nightly`
- `clang`/`libclang` for the bundled libFuzzer runtime

## Run

From the repository root:

```sh
cargo +nightly fuzz run encoded_ops --manifest-path fuzz/Cargo.toml
```

Limit time or iterations for a quick smoke run:

```sh
cargo +nightly fuzz run encoded_ops --manifest-path fuzz/Cargo.toml -- -max_total_time=60
```

The target calls `bevy_playtest_tooling::fuzz::fuzz_encoded_ops`, which decodes
the compact operation stream documented in `crates/bevy_playtest_tooling/src/fuzz.rs`, ignores a
malformed tail, queues valid actions through the normal `ActionQueue`
and `deliver_actions_system`, and runs a fresh `App` for at most
`MAX_FUZZ_FRAMES` (128) frames. It panics if a game transforms a
`Transform` to a non-finite value; hangs are caught by libFuzzer's
`-timeout`.

## Seed corpus

The encoding is documented in [`crates/bevy_playtest_tooling/src/fuzz.rs`](../crates/bevy_playtest_tooling/src/fuzz.rs). Useful
seeds are concatenations of operations, for example:

- `wait(1)`: `00 01 00 00 00`
- `keys(["KeyW"], hold=2)`: `01 01 04 4b 65 79 57 02 00 00 00`
- `click(left, [10, 20], count=1, hold=1)`:
  `02 04 6c 65 66 74` + `f32(10)` + `f32(20)` + `01` + `01 00 00 00`
- `hover([0, 0])`: `04 00 00 00 00 00 00 00 00`
- `pad_connect`: `06`
- `text("Hi")`: `09 02 48 69`

`bevy_playtest_tooling::fuzz::encode_actions` produces exact bytes for any
`Action` list and is handy for generating corpus files or minimizing a
crash input.

## Notes

Do not run long fuzzing in normal local/CI loops. Compile-check the
target with `cargo check --manifest-path fuzz/Cargo.toml` and run the
main crate's targeted decoder/harness tests instead.
