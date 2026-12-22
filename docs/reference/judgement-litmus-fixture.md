# Demon-stack fixture

Reference for `fixtures/demon_stack/`: a hand-authored deterministic
Bevy arena used by the benchmark and evaluation fixture sets.

Six `Demon` entities spawn on a ring and chase a jittered
`PileTarget` with proportional homing and no separation term. The
player scale oscillates and the target jitter is frame-driven, so the
world stays observably alive without wall clock or RNG. All game state
(`Demon`, `Player`, `PileTarget`, `Beat`, `Aura`, `SolveLedger`) is
reflection-registered and inspectable through the state trace.

The fixture is committed wholesale and NOT managed by
`scripts/fetch_bevy_examples.sh`. Its standard battery test runs the
built-in battery against the compiled fixture binary.
