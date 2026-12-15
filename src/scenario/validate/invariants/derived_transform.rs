use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // The compositional identity over Bevy's one
    // canonical derived relationship: for every entity
    // with a Parent, GlobalTransform must equal the
    // parent's GlobalTransform composed with the
    // entity's own Transform, as observed at the SAME
    // settled frame (the driver-loop recorder doctrine
    // — internal consistency of the stored pair, never
    // "did the game call propagate"). Both FP sources
    // the design doc names are addressed by grammar:
    // the `*` default selector means the whole
    // hierarchy is checked unless scoped, and
    // legitimate late-frame GlobalTransform writers
    // (camera smoothing, interpolation ghosts) opt out
    // via `exclude_components` prefixes or the in-game
    // `SkipDerivedConsistency` marker. The shape checks
    // below validate the full authoring surface; the
    // consistency recorder evaluates it per frame.

    // window_s here is the PERSISTENCE soak, not a
    // fly-by discard: consistency defects are state
    // bugs (frozen/stale globals), so a single
    // violating frame is noise and an episode must
    // persist past the soak to count. Required for the
    // same reason as pairwise's: the instant-fire form
    // is an authoring mistake caught once at load.
    match rule.window_s {
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': derived_transform_consistency \
                 requires 'window_s' — the persistence soak in \
                 driver-leaf units (default driver: the frame \
                 clock, so seconds); an inconsistency episode \
                 shorter than the soak is transient noise, not a \
                 state defect",
                rule.name
            )));
        }
        Some(window_s) => {
            if !window_s.is_finite() || window_s <= 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': window_s must be a finite \
                     number > 0 (got {window_s})",
                    rule.name
                )));
            }
            // Declared-rate fit check: same doctrine and
            // arithmetic as the other driver-leaf rules
            // — a soak the run can never elapse is
            // unjudgeable, rejected at load. With no
            // driver declared the soak is consumed in
            // frame-clock seconds, so the same fit check
            // applies at 1 unit/s: the window compares
            // straight against duration_s (mirrors
            // liveness.progress's unelapsed-window
            // rejection). Without it, an over-long window
            // silently discards every episode as
            // sub-soak — a run that proves nothing.
            let effective_wall_s = match rule.driver_units_per_second {
                Some(rate) => {
                    if !rate.is_finite() || rate <= 0.0 {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': driver_units_per_second must be a \
                             finite number > 0 (got {rate})",
                            rule.name
                        )));
                        None
                    } else {
                        Some((window_s / rate) as f64)
                    }
                }
                None => Some(window_s as f64),
            };
            if let Some(effective_wall_s) = effective_wall_s {
                if effective_wall_s > scenario.duration_s as f64 {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': soak window ({window_s} driver units, \
                         {effective_wall_s:.1}s effective) exceeds the run \
                         duration ({duration}s) — a soak the run can never \
                         elapse is unjudgeable; shorten window_s, or adjust \
                         driver_units_per_second",
                        rule.name,
                        duration = scenario.duration_s
                    )));
                }
            }
        }
    }
    // Driver fields: pairwise's both-halves-or-neither
    // doctrine — there is no `resource` to default the
    // host to, and the frame-clock default is seconds
    // by definition (no declarable rate without a
    // driver).
    let has_dr = rule.driver_resource.is_some();
    let has_dp = rule.driver_path.is_some();
    if has_dr != has_dp {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': derived_transform_consistency's driver \
             needs both 'driver_resource' and 'driver_path' — omit \
             both to soak against the frame clock in seconds",
            rule.name
        )));
    }
    if rule.driver_units_per_second.is_some() && !(has_dr && has_dp) {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': driver_units_per_second needs the \
             driver declared ('driver_resource' + 'driver_path') — \
             the default frame-clock driver is seconds by \
             definition and has no declarable rate",
            rule.name
        )));
    }
    for dp in [rule.driver_path.as_deref()].into_iter().flatten() {
        if dp.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'driver_path' must be non-empty — \
                 a blank reflect path resolves the resource root, \
                 never a numeric leaf",
                rule.name
            )));
        }
    }
    for dr in [rule.driver_resource.as_deref()].into_iter().flatten() {
        if dr.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'driver_resource' must be non-empty",
                rule.name
            )));
        }
    }
    // Tolerance: optional, but a nonsense ε (zero or
    // negative) fires on float noise; a non-finite one
    // accepts everything.
    if let Some(tol) = rule.tolerance {
        if !tol.is_finite() || tol <= 0.0 {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': tolerance must be a finite \
                 number > 0 (got {tol}) — it is the per-element \
                 slack between observed and parent-composed \
                 GlobalTransform; zero fires on f32 composition \
                 noise, non-finite accepts everything",
                rule.name
            )));
        }
    }
    // exclude_components entries must be non-empty
    // strings; blank prefixes match every component.
    for prefix in &rule.exclude_components {
        if prefix.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': exclude_components entries must \
                 be non-empty — a blank prefix excludes every \
                 component",
                rule.name
            )));
        }
    }
    // A grace window that swallows the whole run leaves
    // no judged frame — the rule would silently prove
    // nothing. Same doctrine as liveness.timeout_s
    // shorter than one frame: reject loudly at load.
    // The frame count matches the driver's tick
    // arithmetic (duration_s * tps, ceiled) so the
    // message's number is the truth.
    if let Some(grace) = rule.grace_frames {
        let total_frames = (scenario.duration_s * scenario.tps as f32).ceil() as u64;
        if grace as u64 >= total_frames {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': grace_frames ({grace}) skips every \
                 frame of the run ({total_frames} frames from \
                 duration_s {duration}s at tps {tps}) — the rule \
                 would never be judged; shorten the grace or \
                 lengthen the run",
                rule.name,
                duration = scenario.duration_s,
                tps = scenario.tps
            )));
        }
        // The compound fit: grace and soak consume the
        // same frame budget from opposite ends. An
        // episode can only accrue span on JUDGED frames
        // (post-grace), so a window longer than the
        // post-grace remainder is unjudgeable even when
        // it fits the whole run — the grace ate the only
        // frames that could have accrued the span.
        else if let Some(window_s) = rule.window_s {
            if rule.driver_units_per_second.is_none() {
                let judged_s = scenario.duration_s - (grace as f32 / scenario.tps as f32);
                if window_s > judged_s {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': soak window ({window_s}s) does not \
                         fit the judged frames the grace leaves behind \
                         ({juded}s after grace_frames {grace} of \
                         {duration}s at tps {tps}) — the episode \
                         could never accrue span past the soak; \
                         shorten window_s or grace_frames",
                        rule.name,
                        juded = judged_s,
                        duration = scenario.duration_s,
                        tps = scenario.tps
                    )));
                }
            }
        }
    }
    // Foreign fields: the reserved-field doctrine.
    // eventually_s is left to the generic check so one
    // defect yields one error.
    if rule.check.is_some()
        || rule.value.is_some()
        || rule.path.is_some()
        || rule.resource.is_some()
        || rule.min_distance.is_some()
        || rule.min_x.is_some()
        || rule.max_x.is_some()
        || rule.min_y.is_some()
        || rule.max_y.is_some()
        || rule.min_z.is_some()
        || rule.max_z.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': derived_transform_consistency does \
             not use check/value/path/resource/min_distance/bounds — \
             it checks the GlobalTransform == \
             parent-GlobalTransform ∘ Transform identity with \
             tolerance and folds violating frames into \
             episodes within window_s",
            rule.name
        )));
    }
}
