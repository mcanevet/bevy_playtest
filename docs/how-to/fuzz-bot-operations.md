# Fuzz bot operations with cargo-fuzz

Use the unpublished `bevy_playtest_tooling` crate and the excluded `fuzz/` package to throw arbitrary
bytes at the playtest harness's bot action decoder and delivery loop.

## What is exercised

`bevy_playtest_tooling::fuzz` defines a compact byte encoding for the full
`Action` language (`Wait`, `Keys`, `Click`, `Drag`, `Hover`, `Scroll`,
`PadConnect`, `PadButton`, `PadAxis`, `Text`). A buffer is a concatenation
of at most 32 operations; strings are length-prefixed UTF-8 with a
128-byte cap, and operation counts/path lengths have fixed caps. See the
table in `crates/bevy_playtest_tooling/src/fuzz.rs` for the exact wire format.

The decoder is strict (`decode_actions`) and lenient
(`decode_actions_lossy`): both check every length and cap before
allocating, reject unknown tags/truncation/invalid UTF-8 with an error,
and never panic on arbitrary bytes. The lenient form returns the valid
prefix and ignores a malformed tail.

`fuzz_encoded_ops(bytes)` feeds the decoded actions through the normal
`ActionQueue` / `deliver_actions_system` input-delivery path in a fresh
headless `App`, bounded to 128 frames. It asserts that any game
`Transform` remains finite; libFuzzer reports panics and timeouts.
`fuzz_encoded_ops_with(bytes, build)` lets a target install custom game
systems/resources before the loop.

## Run the fuzzer

Requires nightly Rust, `cargo-fuzz`, and clang/libclang:

```sh
cargo +nightly fuzz run encoded_ops --manifest-path fuzz/Cargo.toml
```

For a short bounded run:

```sh
cargo +nightly fuzz run encoded_ops --manifest-path fuzz/Cargo.toml -- -max_total_time=60
```

The fuzz package is standalone (`[workspace]` in `fuzz/Cargo.toml`) so
`libfuzzer-sys` is never added to the main crate's default features or
normal builds.

## Compile-check without fuzzing

```sh
cargo check --manifest-path fuzz/Cargo.toml
cargo test -p bevy_playtest_tooling --lib
```

The targeted unit tests cover round-tripping every action variant,
empty/truncated/random bytes, cap enforcement, malformed tails, and a
minimal harness smoke run. Seed-corpus notes and byte examples live in
`fuzz/README.md`.
