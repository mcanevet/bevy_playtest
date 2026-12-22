# demon_stack — hand-authored arena fixture

A tiny hand-authored Bevy game whose demons converge on a jittered
target with no separation term, collapsing into a sustained contact
pile. It is committed wholesale and NOT managed by
`scripts/fetch_bevy_examples.sh`.

The fixture exercises the built-in battery on a deterministic,
reflection-registered arena: six `Demon` entities, a breathing
`Player`, a reflected `PileTarget` resource and a registered `Frame`
counter. It is used by the benchmark and evaluation fixture sets.

## Running

Standard battery tier (same as every fixture):

```sh
cargo test --manifest-path fixtures/demon_stack/Cargo.toml
```
