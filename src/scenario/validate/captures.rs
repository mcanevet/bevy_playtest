use super::*;

/// Validate the authored `captures` list (the walkthrough grammar).
/// Every rejection is a load-time honesty finding — the doctrine
/// throughout the harness: a malformed capture must never
/// silently never-fire and leave a missing PNG the author
/// discovers only in the output directory.
///
/// Checks (ballot-ratified shapes):
/// 1. EXACTLY ONE trigger form per capture (frame, on_event,
///    on_transition) — missing or multiple both reject, naming the
///    tag.
/// 2. Tag discipline: non-blank, path-safe (filename stem), and
///    globally unique within the scenario (PNGs are tag-named —
///    duplicates would clobber each other).
/// 3. Frame-budget discipline (frame triggers only, since event/
///    transition triggers fire whenever the game does the thing):
///    frame + settle_frames must land inside the total tick budget
///    (duration_s * tps, same computation as the run-length caps),
///    or the capture can never fire.
/// 4. Same-frame collision: two frame-triggered captures settling
///    on the SAME effective frame serialize on the one-dispatch-
///    per-frame wire (the upstream duplicate-target drop, quirk A);
///    reject the collision at load, not as a mid-run warning.
pub(super) fn validate_captures(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    if scenario.captures.is_empty() {
        return; // Opt-in grammar: nothing authored, nothing to check.
    }
    // D6a load-rejection: a build without the `screen`
    // feature has no capture engine — authored captures could only
    // parse and never fire, surfacing as missing PNGs long after the
    // fact. Reject LOUDLY at load instead (never silence).
    // The return skips the feature-gated block below; clippy sees it
    // as the last statement only when that block is compiled out.
    #[cfg(not(feature = "screen"))]
    #[allow(clippy::needless_return)]
    {
        errors.push(ScenarioError::Rejected(format!(
            "scenario authors {} capture(s), but this bevy_playtest \
                 build lacks the `screen` feature: the \
                 capture engine is compiled out and the captures \
                 could never fire (they would silently vanish; add \
                 the feature or remove the captures)",
            scenario.captures.len()
        )));
        return;
    }
    #[cfg(feature = "screen")]
    {
        // Total tick budget, mirroring the run-length cap's arithmetic.
        let total_ticks =
            super::timing::seconds_to_ticks_ceil(scenario.duration_s, scenario.tps).unwrap_or(0);
        let mut seen_tags: std::collections::HashSet<&str> = std::collections::HashSet::new();
        // Effective (settled) frame per capture, for collision checks
        // (frame triggers only — event/transition captures fire when
        // they fire; colliding with a frame capture is runtime
        // serialization's business, handled by the one-in-flight
        // discipline, and does not lose a capture).
        let mut settled_frames: std::collections::HashSet<u64> = std::collections::HashSet::new();
        for cap in &scenario.captures {
            // on_event grammar: this layer checks SHAPE only (the
            // exactly-one-trigger rule below). The short-name
            // RESOLUTION runs at run START (the driver, before the
            // first tick): it needs the World (registered channels),
            // and run-start is still "load time" from the author's
            // perspective — the run never ticks, they get the
            // structured rejection naming the typo'd name or the
            // masked-build condition.
            if cap.on_event.is_some() {
                let name = cap.on_event.as_deref().unwrap_or("").trim();
                if name.is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "capture '{}' uses on_event with a blank name — \
                         name the message type by its final path segment",
                        cap.tag
                    )));
                }
            }
            // 1. Exactly-one trigger form.
            let forms = [
                cap.frame.is_some(),
                cap.on_event.is_some(),
                cap.on_transition.is_some(),
            ]
            .iter()
            .filter(|b| **b)
            .count();
            if forms == 0 {
                errors.push(ScenarioError::Rejected(format!(
                    "capture '{}' declares no trigger — exactly one of frame, \
                 on_event, or on_transition is required",
                    cap.tag
                )));
            } else if forms > 1 {
                errors.push(ScenarioError::Rejected(format!(
                    "capture '{}' declares multiple triggers — exactly one of \
                 frame, on_event, or on_transition is required",
                    cap.tag
                )));
            }
            // 2. Tag discipline.
            let tag = cap.tag.trim();
            if tag.is_empty() {
                errors.push(ScenarioError::Rejected(
                    "capture tags must not be blank — a blank tag is a \
                 filename collision waiting to happen and a typo in \
                 intent, indistinguishable from a mistake"
                        .into(),
                ));
            } else if tag.chars().any(|c| {
                c.is_whitespace()
                    || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            }) {
                errors.push(ScenarioError::Rejected(format!(
                    "capture tag '{}' contains filename-unsafe characters \
                 (whitespace, separators, or reserved punctuation) — tags \
                 are PNG filename stems",
                    cap.tag
                )));
            }
            if !seen_tags.insert(cap.tag.as_str()) {
                errors.push(ScenarioError::Rejected(format!(
                    "duplicate capture tag '{}' — tags must be unique within a \
                 scenario; tag-named PNG files would overwrite each other",
                    cap.tag
                )));
            }
            // Auto-tag reservation (r1 NIT 1): the engine mints
            // `explore_<zero-padded digits>` tags for new-place
            // auto-captures and filters its own traffic by that
            // exact grammar (walkthrough header, manifest,
            // summary). An AUTHORED tag in the reserved pattern
            // would be misclassified as auto traffic in every
            // downstream count (its PNG counted against the auto
            // line while never appearing in the authored walk).
            // Reserve the pattern; `explore_cave` and friends stay
            // lawful for authors.
            if crate::discovery::captures::is_auto_explore_tag(&cap.tag) {
                errors.push(ScenarioError::Rejected(format!(
                    "capture tag '{}' is reserved for explorer auto-captures \
                 (explore_ followed by digits) — pick a different tag; \
                 the harness mints tags of that shape at runtime and \
                 would misattribute the PNG to the auto-capture ledger",
                    cap.tag
                )));
            }
            // 3. Frame-budget discipline (frame triggers).
            if let Some(frame) = cap.frame {
                let settle = cap.settle_frames.unwrap_or(0);
                let effective = frame.saturating_add(settle);
                if effective >= total_ticks {
                    errors.push(ScenarioError::Rejected(format!(
                        "capture '{}' settles at frame {} (frame {frame} + \
                     settle {settle}), past the run's total tick budget \
                     {total_ticks} (duration_s {} x tps {}) — it can never \
                     fire; author it earlier or extend duration_s",
                        cap.tag, effective, scenario.duration_s, scenario.tps
                    )));
                } else if !settled_frames.insert(effective) {
                    // 4. Same-frame collision.
                    errors.push(ScenarioError::Rejected(format!(
                        "capture '{}' collides on settled frame {effective} with an \
                     earlier capture — two frame captures landing on the same \
                     frame cannot both dispatch (one screenshot request per \
                     render frame — the upstream duplicate-target drop); use \
                     distinct frames or tags",
                        cap.tag
                    )));
                }
            }
        }
    } // cfg(scenario-captures)
}

/// Explore-driven auto-captures: the SCENARIO-FIELD layer of the
/// free-walkthrough feature. Runs BEFORE the (superblock) feature
/// gate on purpose: an author who turns it on in a screen-less build
/// gets the load rejection here, not silence later.
pub(super) fn validate_explore_captures(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    let Some(n) = scenario.explore_captures else {
        return; // Absent = off (additive-field doctrine).
    };
    if n == 0 {
        errors.push(ScenarioError::Rejected(
            "explore_captures 0 is a no-op masquerading as configuration — \
             omit the field (off) or set >= 1"
                .into(),
        ));
        return;
    }
    if n > 512 {
        errors.push(ScenarioError::Rejected(format!(
            "explore_captures {n} exceeds the sanity cap 512 — each capture is a \
             real render; bound the walkthrough"
        )));
        return;
    }
    // Authoring honesty: the field promises NEW-PLACE auto-captures.
    // Only an ACTIVE explorer bot first-reaches places; any other
    // bot set — and equally a PASSIVE explorer (the driver's
    // milestone tracking runs only for non-passive explorers) —
    // makes the promise vacuous. Reject loudly (loud-early
    // doctrine) rather than parsing into a silent no-op (the
    // component-names lesson): a configured-on knob that
    // produces zero rows, zero findings and zero summary lines
    // is the "believed it ran" failure mode at its purest.
    let has_active_explorer = scenario
        .bot
        .as_ref()
        .is_some_and(|bot| bot.bot_type == crate::enums::BotType::Explorer && !bot.passive);
    if !has_active_explorer {
        errors.push(ScenarioError::Rejected(
            "explore_captures is set but the scenario has no ACTIVE explorer \
             bot — only a non-passive explorer first-reaches new places \
             (a passive explorer reaches no places), so the promise \
             is vacuous; add a \"type\": \"explorer\" bot without \
             \"passive\": true, or remove the field"
                .into(),
        ));
    }
    if !cfg!(feature = "screen") {
        errors.push(ScenarioError::Rejected(
            "explore_captures is set but this bevy_playtest build lacks the \
             `screen` feature: the capture engine is compiled out"
                .into(),
        ));
    }
}
