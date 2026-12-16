//! Seeded by scripts/fetch_bevy_examples.sh — COMMITTED, edit freely.
//! Plain `cargo test` runs the default playtest battery against the
//! game binary (compiled with the playtest feature via the
//! self-dev-dependency). Per-game assertions belong here.
//!
//! This game is the canonical non-WASD fixture: its whole interactive
//! surface is `Digit1`/`Digit2` level selection. The explorer's source
//! scan (milliseconds; this test binary's runtime `CARGO_MANIFEST_DIR`
//! IS the fixture crate, so the scan walks this game's `src/`) feeds
//! both keys as its `code` evidence tier, so the explorer presses them
//! out of the box and the input-layer verdicts go clean.
//!
//! `--test-threads=1` is mandatory for the fixture battery
//! (`run_scenario` is exclusive per process).
#[cfg(feature = "playtest")]
mod playtests {
    #[test]
    fn playtest_battery() {
        // ZERO config: no env vars, no scenario file. Golden verdict:
        // the stock demo exposes no verifiable progress surface, so the
        // battery's honest finding (`stalled_progress_advisory`) is pinned
        // present and ALONE — a re-greening is an oracle regression, any
        // extra finding is a misfire.
        let report = bevy_playtest::battery::run_and_expect_findings(
            env!("CARGO_BIN_EXE_fixture_loading_screen"),
            bevy_playtest::battery::BUILTIN_BATTERY,
            &[(
                "stalled_progress_advisory",
                "run",
                "no verifiable progress surface",
            )],
        );
        // The explorer's source scan supplied Digit1/Digit2 in its code
        // tier and LoadingState changed accordingly.
        let trace = report.state_trace.as_ref().expect("state trace");
        assert!(
            trace
                .resource_changes
                .iter()
                .any(|r| r.name.ends_with("::LoadingState")),
            "the explorer must load levels through Digit1/Digit2: {trace:?}"
        );
    }
}

// `cargo package` strips `[dev-dependencies]`, so the self-dev-dependency
// that auto-activates `playtest` is gone in an unpacked archive. Rather
// than fail to compile (missing `bevy_playtest`) or silently run zero
// playtests, surface it as an ignored test pointing at the fix.
#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn playtest_battery() {}
