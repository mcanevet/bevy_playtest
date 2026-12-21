# Why the bot is seeded

Nondeterminism without reproducibility is just flakiness. Every scenario
carries a seed; a bug report that includes the seed is a reproducer
anyone can run.

Bot input itself is deterministic by construction. The scripted bot runs
fully authored frame-indexed inputs (`key_presses`, `mouse_clicks`,
`mouse_motion`, `mouse_scrolls`, gamepad lists): the same document
produces the same inputs byte for byte. The explorer scheduler is a pure
function of the observed input surface and its reaction records, so it
makes no hidden random draws either. There is no recorded choice stream;
the report's `action_log` is the bot's action record.

The scenario seed still matters for the game process. The battery feeds
it to the deterministic OS-randomness shim (`getrandom()` interception)
so a game whose own startup randomness goes through libc sees the same
stream across runs and seed-sweep members. `BEVY_PLAYTEST_SEED` overrides
the declared seed for a single run, and the report's reproduction line
carries the effective seed. The default scheduler makes no seed-based choices given the same
observed state and history. The Linux shim (currently on by default in
battery runs) can vary calls to the intercepted `getrandom` symbol. A
game can still be nondeterministic if it uses an uncovered entropy
source or wall-clock reads.
