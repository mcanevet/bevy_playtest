//! Seeded by scripts/fetch_bevy_examples.sh — COMMITTED, edit freely.
//! Plain `cargo test` runs the default playtest battery against the
//! game binary (compiled with the playtest feature via the
//! self-dev-dependency). Per-game assertions belong here.
//!
//! Golden verdict: this stock demo exposes no verifiable progress
//! surface (its state types derive no `Reflect`, and engine types
//! are excluded from the surface by doctrine). The rules audit
//! demoted the progress advisories — an undeclared scenario is
//! silent — so the battery's verdict is CLEAN: any new finding is a
//! real regression or an oracle misfire. The explorer clicks New Game
//! on the static menu (no idle soft-lock, so `frozen_world` stays
//! silent too); the test also pins that a game was started.
#[cfg(feature = "playtest")]
#[test]
fn playtest_battery() {
    let report = bevy_playtest::battery::run_and_expect_findings(
        env!("CARGO_BIN_EXE_fixture_mines"),
        bevy_playtest::battery::BUILTIN_BATTERY,
        &[],
    );
    let trace = report.state_trace.as_ref().expect("state trace");
    assert!(
        trace.schedules_run.iter().any(|s| s.label == "OnEnter(Playing)"),
        "the explorer must leave the menu and start a game: {trace:?}"
    );
}

// `cargo package` strips `[dev-dependencies]`, so the self-dev-dependency
// that auto-activates `playtest` is gone in an unpacked archive. Rather
// than fail to compile (missing `bevy_playtest`) or silently run zero
// playtests, surface it as an ignored test pointing at the fix.
#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn playtest_battery() {}
