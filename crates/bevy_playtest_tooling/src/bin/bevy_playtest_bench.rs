//! Oracle benchmark runner: execute one planted-bug variant (or the
//! clean control) of a fixture and, after CI collects the per-variant
//! artifacts, combine them into the scored per-fixture report.
//!
//! ```text
//! bevy_playtest_bench --manifest benchmark/bugs/mines.json \
//!     --binary target/debug/fixture_mines --variant clean \
//!     [--seeds 20] [--frames 5000] [--json-out bench-mines-clean.json]
//!
//! bevy_playtest_bench --manifest benchmark/bugs/mines.json \
//!     --combine --inputs bench-mines-*.json [--json-out bench-mines.json]
//!
//! bevy_playtest_bench --apply-patch benchmark/patches/mines/x.patch \
//!     --fixture-dir fixtures/mines
//! ```
//!
//! Prints markdown for the CI step summary and writes JSON when asked.
//! Exit code 0 even on findings: this measures, it does not gate.

use std::path::PathBuf;

use bevy_playtest::scenario::BotPolicy;
use bevy_playtest_tooling::benchmark::{
    apply_patch, combine, run_variant_with_policy, BugManifest, VariantResult,
};

fn main() {
    let mut manifest: Option<PathBuf> = None;
    let mut binary: Option<String> = None;
    let mut variant: Option<String> = None;
    let mut seeds: u64 = 20;
    let mut frames: u64 = 5000;
    let mut json_out: Option<PathBuf> = None;
    let mut combine_mode = false;
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut apply_patch_path: Option<PathBuf> = None;
    let mut fixture_dir: Option<PathBuf> = None;
    let mut policy = BotPolicy::Scheduler;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .unwrap_or_else(|| usage(&format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--manifest" => manifest = Some(value().into()),
            "--binary" => binary = Some(value()),
            "--variant" => variant = Some(value()),
            "--seeds" => {
                seeds = value()
                    .parse()
                    .unwrap_or_else(|_| usage("--seeds: integer"))
            }
            "--frames" => {
                frames = value()
                    .parse()
                    .unwrap_or_else(|_| usage("--frames: integer"))
            }
            "--json-out" => json_out = Some(value().into()),
            "--combine" => combine_mode = true,
            "--inputs" => inputs.push(value().into()),
            "--apply-patch" => apply_patch_path = Some(value().into()),
            "--fixture-dir" => fixture_dir = Some(value().into()),
            "--policy" => {
                policy = value()
                    .parse()
                    .unwrap_or_else(|_| usage("--policy: scheduler or learned"))
            }
            other => usage(&format!("unknown argument {other}")),
        }
    }

    if let Some(patch) = apply_patch_path {
        let dir =
            fixture_dir.unwrap_or_else(|| usage("--fixture-dir is required with --apply-patch"));
        if let Err(e) = apply_patch(&dir, &patch) {
            eprintln!("bevy_playtest_bench: {e}");
            std::process::exit(2);
        }
        println!("Applied {} to {}", patch.display(), dir.display());
        return;
    }

    let manifest_path = manifest.unwrap_or_else(|| usage("--manifest is required"));
    let text = std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|e| usage(&format!("read {}: {e}", manifest_path.display())));
    let parsed: BugManifest = serde_json::from_str(&text)
        .unwrap_or_else(|e| usage(&format!("parse {}: {e}", manifest_path.display())));
    let repo_root = std::env::current_dir().expect("current dir");

    if combine_mode {
        if inputs.is_empty() {
            usage("--combine needs at least one --inputs FILE");
        }
        let mut variants = Vec::new();
        for path in &inputs {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|e| usage(&format!("read {}: {e}", path.display())));
            let v: VariantResult = serde_json::from_str(&text)
                .unwrap_or_else(|e| usage(&format!("parse {}: {e}", path.display())));
            variants.push(v);
        }
        let report = match combine(&parsed, variants) {
            Ok(r) => r,
            Err(e) => usage(&e),
        };
        print!("{}", report.to_markdown());
        if let Some(path) = json_out {
            let json = serde_json::to_string_pretty(&report).expect("serialize report");
            std::fs::write(&path, json)
                .unwrap_or_else(|e| usage(&format!("write {}: {e}", path.display())));
        }
        return;
    }

    let variant = variant.unwrap_or_else(|| usage("--variant is required (or use --combine)"));
    let binary = binary.unwrap_or_else(|| usage("--binary is required"));
    let seed_list: Vec<u64> = (1..=seeds).collect();
    let result = match run_variant_with_policy(
        &parsed, &repo_root, &binary, &variant, &seed_list, frames, policy,
    ) {
        Ok(r) => r,
        Err(e) => usage(&e),
    };
    print!("{}", result.to_markdown());
    if let Some(path) = json_out {
        let json = serde_json::to_string_pretty(&result).expect("serialize result");
        std::fs::write(&path, json)
            .unwrap_or_else(|e| usage(&format!("write {}: {e}", path.display())));
    }
}

fn usage(msg: &str) -> ! {
    eprintln!(
        "bevy_playtest_bench: {msg}\nusage:\n  bevy_playtest_bench --manifest FILE --binary PATH \
         --variant clean|BUG_ID [--seeds N] [--frames N] [--policy scheduler|learned] [--json-out FILE]\n  \
         bevy_playtest_bench --manifest FILE --combine --inputs FILE [--inputs FILE ...] \
         [--json-out FILE]\n  \
         bevy_playtest_bench --apply-patch PATCH --fixture-dir DIR"
    );
    std::process::exit(2);
}
