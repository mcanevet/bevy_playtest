//! Seeded by scripts/fetch_bevy_examples.sh — COMMITTED, edit freely.
//! Plain `cargo test` runs the default playtest battery against the
//! game binary (compiled with the playtest feature via the
//! self-dev-dependency). Per-game assertions belong here.
//!
//! Golden verdict — the phantom-write exhibit: this stock demo is a
//! settled physics scene that keeps REWRITING its transforms with
//! bit-identical values every frame. `Changed<Transform>` fires
//! constantly, so the old change-streak liveness oracle is fooled
//! and passes; the value-hash phantom-write check catches it. The
//! demo also exposes no verifiable progress surface (no `Reflect`
//! game types), so the run carries exactly two findings — both
//! pinned present and pinned ALONE below: lose the phantom finding
//! and the detector regressed; gain any other and an oracle
//! misfired.
//!
//! The scenario is an explicit passive observe-only run: with any
//! input the scene stops being settled and the phantom-write exhibit
//! disappears, so the test pins the oracle against a no-input run
//! rather than the default exploring battery.
#[cfg(feature = "playtest")]
#[test]
fn playtest_battery() {
    const PASSIVE_SCENARIO: &str = r#"{
        "name": "battery",
        "bot": { "type": "explorer", "seed": 42, "passive": true },
        "duration_s": 20.0,
        "liveness": { "timeout_s": 15.0 }
    }"#;
    let dir = std::env::temp_dir().join(format!(
        "bevy_playtest_desk_toy_passive_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("temp scenario dir creatable");
    let path = dir.join("passive_scenario.json");
    std::fs::write(&path, PASSIVE_SCENARIO).expect("scenario file writable");
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir);
    bevy_playtest::battery::run_and_expect_findings(
        env!("CARGO_BIN_EXE_fixture_desk_toy"),
        path.to_str().expect("temp scenario path is UTF-8"),
        &[
            (
                "frozen_world",
                "world",
                "phantom writes: Changed<Transform> fired on every frame",
            ),
            (
                "stalled_progress_advisory",
                "run",
                "no verifiable progress surface",
            ),
        ],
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
