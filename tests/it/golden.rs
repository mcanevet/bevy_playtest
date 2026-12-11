//! Golden report snapshots: the safety net for refactoring the harness.
//!
//! [`check`] compares a run's [`PlaytestReport`] with the committed
//! snapshot `tests/golden/<name>.json` and fails with the list of JSON
//! paths that differ. A refactoring that keeps behaviour must keep every
//! snapshot identical; an intended change updates the snapshots in the
//! same commit, so the diff shows what changed.
//!
//! Update (or create) snapshots by running the tests with
//! `UPDATE_GOLDEN=1` set, e.g. `UPDATE_GOLDEN=1 cargo nextest run
//! --all-features`: every test calling [`check`] then writes its snapshot
//! instead of comparing. The variable deliberately does not start with
//! `BEVY_PLAYTEST_`: game processes reject unknown variables with that
//! prefix.
//!
//! Tests whose report depends on the renderer itself (GPU render and
//! screen liveness, capture digests and whether a capture lands) take no
//! snapshot: their pixels legitimately differ between GPUs and drivers.
//!
//! Fields that change from run to run are masked or dropped (see
//! [`normalized`]): wall-clock time, temp paths, and everything that
//! depends on GPU readback timing (pixel screen liveness).

use bevy_playtest::state::PlaytestReport;
use serde_json::Value;
use std::path::PathBuf;

/// Report fields that change between identical runs, as JSON pointers
/// (`*` matches every array element or object key).
const VOLATILE: &[&str] = &[
    "/wall_time_s",
    "/metrics/worst_frame_ms",
    // Temp paths: per-process counters and process ids.
    "/captures/*/outdir",
    "/issue_gate/path",
];

/// Rule whose findings depend on GPU readback timing.
const GPU_TIMED_RULE: &str = "screen_liveness";

/// Environment variable that switches [`check`] from comparing to writing.
pub const UPDATE_ENV: &str = "UPDATE_GOLDEN";

/// How many differing paths a failure lists.
const MAX_DIFFS: usize = 20;

fn snapshot_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.json"))
}

/// The report as JSON with the volatile fields masked.
///
/// Pixel screen liveness depends on when asynchronous GPU readbacks
/// finish. In reports where it ran: its section and its findings are
/// dropped, the finding summary is masked (its counts include those
/// findings), and UI entity ids are masked (each capture spawns a
/// `Screenshot` entity in the game world, so the number of captures
/// shifts later entity ids). The decision depends only on the section
/// being present, never on what the GPU timing produced, so both sides
/// of a comparison are masked the same way.
///
/// The value is written to text and read back, exactly as a snapshot
/// file is, so floats compare the same way on both sides.
pub fn normalized(report: &PlaytestReport) -> Value {
    let mut value = serde_json::to_value(report).expect("report serializes");
    let gpu_timed = value
        .pointer("/screen_liveness")
        .is_some_and(|section| !section.is_null());
    if let Some(object) = value.as_object_mut() {
        object.remove("screen_liveness");
    }
    if let Some(Value::Array(violations)) = value.pointer_mut("/violations") {
        violations.retain(|v| v.get("rule").and_then(Value::as_str) != Some(GPU_TIMED_RULE));
    }
    let mut patterns: Vec<&str> = VOLATILE.to_vec();
    if gpu_timed {
        patterns.extend([
            "/finding_summary",
            "/ui_surface/interactables/*/entity",
            "/ui_surface/notes",
        ]);
    }
    for pattern in patterns {
        let segments: Vec<&str> = pattern.split('/').skip(1).collect();
        mask(&mut value, &segments);
    }
    let text = serde_json::to_string(&value).expect("serializes");
    serde_json::from_str(&text).expect("round-trips")
}

/// Replace every value matching `segments` (`*` = any key or index).
fn mask(value: &mut Value, segments: &[&str]) {
    let Some((first, rest)) = segments.split_first() else {
        *value = Value::String("<masked>".into());
        return;
    };
    match (value, *first) {
        (Value::Array(items), "*") => items.iter_mut().for_each(|v| mask(v, rest)),
        (Value::Object(map), "*") => map.values_mut().for_each(|v| mask(v, rest)),
        (Value::Object(map), key) => {
            if let Some(v) = map.get_mut(key) {
                mask(v, rest);
            }
        }
        (Value::Array(items), index) => {
            if let Some(v) = index.parse::<usize>().ok().and_then(|i| items.get_mut(i)) {
                mask(v, rest);
            }
        }
        _ => {}
    }
}

/// Compare `report` with the snapshot called `name` (or write it when
/// [`UPDATE_ENV`] is set). `name` must be unique across the suite; use
/// `"<module>__<test>"`.
pub fn check(name: &str, report: &PlaytestReport) {
    let actual = normalized(report);
    let path = snapshot_path(name);
    if std::env::var_os(UPDATE_ENV).is_some() {
        std::fs::create_dir_all(path.parent().expect("has a parent")).expect("golden dir");
        let mut text = serde_json::to_string_pretty(&actual).expect("serializes");
        text.push('\n');
        std::fs::write(&path, text).expect("snapshot written");
        return;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        panic!(
            "no golden snapshot {}: create it with {UPDATE_ENV}=1",
            path.display()
        );
    };
    let expected: Value = serde_json::from_str(&text).expect("snapshot is JSON");
    let mut diffs = Vec::new();
    diff("", &expected, &actual, &mut diffs);
    if !diffs.is_empty() {
        let shown: Vec<String> = diffs.iter().take(MAX_DIFFS).cloned().collect();
        panic!(
            "report differs from golden snapshot {} at {} path(s):\n  {}{}\n\
             If the change is intended, update with {UPDATE_ENV}=1 and commit the diff.",
            path.display(),
            diffs.len(),
            shown.join("\n  "),
            if diffs.len() > MAX_DIFFS {
                "\n  ..."
            } else {
                ""
            },
        );
    }
}

/// Collect the JSON pointer of every place where `expected` and `actual`
/// differ, with a short rendering of both sides.
fn diff(at: &str, expected: &Value, actual: &Value, out: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            for (key, ev) in e {
                let path = format!("{at}/{key}");
                match a.get(key) {
                    Some(av) => diff(&path, ev, av, out),
                    None => out.push(format!("{path}: removed (was {})", short(ev))),
                }
            }
            for (key, av) in a {
                if !e.contains_key(key) {
                    out.push(format!("{at}/{key}: added ({})", short(av)));
                }
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            if e.len() != a.len() {
                out.push(format!("{at}: length {} -> {}", e.len(), a.len()));
            }
            for (i, (ev, av)) in e.iter().zip(a).enumerate() {
                diff(&format!("{at}/{i}"), ev, av, out);
            }
        }
        _ if expected != actual => {
            out.push(format!("{at}: {} -> {}", short(expected), short(actual)));
        }
        _ => {}
    }
}

fn short(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() > 80 {
        format!("{}...", text.chars().take(80).collect::<String>())
    } else {
        text
    }
}
