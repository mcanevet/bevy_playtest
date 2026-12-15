use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // Agreement/relative-frame family, rung 1: the
    // entity-anchored box. Judged entities must stay
    // inside (or, inverted, outside) a box CENTERED on
    // an anchor entity's LIVE translation — the moving
    // anchor is what forbidden_region cannot express
    // (its box is world-fixed). The two anchor
    // use-cases are opposite obligations, so
    // `must_stay` is REQUIRED and explicit: a default
    // would silently pick a side.
    let name_names: Vec<String> = match rule.target_selector.as_ref() {
        Some(crate::enums::TargetSelector::WithComponent { name }) => {
            vec![name.clone()]
        }
        Some(crate::enums::TargetSelector::WithComponentAny { names }) => {
            if names.is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component_any list must name \
                     at least one component",
                    rule.name
                )));
            }
            names.clone()
        }
        _ => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': entity_containment requires \
             'target_selector: {{\"with_component\": {{\"name\": ...}}}}' \
             — the rule judges a named component's entities against \
             the anchored box; 'all' would judge every Transform in \
             the world (walls, camera, UI) against it",
                rule.name
            )));
            return;
        }
    };
    for name in &name_names {
        if name.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': target_selector names must be non-empty",
                rule.name
            )));
        }
    }
    let anchor_name_names: Vec<String> = match rule.anchor_selector.as_ref() {
        Some(crate::enums::TargetSelector::WithComponent { name }) => {
            vec![name.clone()]
        }
        Some(crate::enums::TargetSelector::WithComponentAny { names }) => {
            if names.is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component_any list must name \
                     at least one component",
                    rule.name
                )));
            }
            names.clone()
        }
        _ => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': entity_containment requires \
             'anchor_selector: {{\"with_component\": {{\"name\": ...}}}}' \
             — the box is centered on the anchor's live translation; \
             a world-fixed box is forbidden_region's job",
                rule.name
            )));
            return;
        }
    };
    for anchor_name in &anchor_name_names {
        if anchor_name.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': anchor_selector names must be non-empty",
                rule.name
            )));
        }
    }
    let Some(half) = rule.anchor_half_extents else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': entity_containment requires \
             'anchor_half_extents' — the per-axis half-size of the \
             anchored box, e.g. [1.1, 1.1, 1.1]",
            rule.name
        )));
        return;
    };
    if half.iter().any(|h| !h.is_finite() || *h <= 0.0) {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': anchor_half_extents must be finite \
             and > 0 in every axis (got {half:?}) — a zero-thickness \
             box is a plane, not a volume",
            rule.name
        )));
    }
    let Some(_side) = rule.must_stay else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': entity_containment requires \
             'must_stay: \"inside\" | \"outside\"' — the polarity is \
             the author's core declaration (inside = the follower \
             relation: camera follow, riders; outside = the exclusion \
             relation: personal space, solid overlap) and has no \
             safe default",
            rule.name
        )));
        return;
    };
    // The soak grammar is forbidden_region's verbatim:
    // window_s OPTIONAL (absent = the instant-fire form
    // — every excursion episode is a finding, no
    // minimum dwell), driver fields require window_s
    // all-or-none and measure the soak in the declared
    // driver's own units.
    match rule.window_s {
        None => {
            if rule.driver_resource.is_some()
                || rule.driver_path.is_some()
                || rule.driver_units_per_second.is_some()
            {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': entity_containment driver fields \
                     need 'window_s' — they measure the soak, and \
                     without a window there is nothing to measure; \
                     omit them for the instant-fire form",
                    rule.name
                )));
            }
        }
        Some(window_s) => {
            if !window_s.is_finite() || window_s <= 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': window_s must be a finite \
                     number > 0 (got {window_s})",
                    rule.name
                )));
            }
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
    // Driver fields: both-halves-or-neither, the
    // pairwise/forbidden_region doctrine verbatim.
    let has_dr = rule.driver_resource.is_some();
    let has_dp = rule.driver_path.is_some();
    if has_dr != has_dp {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': entity_containment's driver needs \
             both 'driver_resource' and 'driver_path' — omit both \
             to soak against the frame clock in seconds",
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
    // Foreign fields: the reserved surface of other
    // rules must not ride along silently.
    if rule.check.is_some()
        || rule.value.is_some()
        || rule.path.is_some()
        || rule.resource.is_some()
        || rule.min_distance.is_some()
        || rule.tolerance.is_some()
        || rule.grace_frames.is_some()
        || !rule.exclude_components.is_empty()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': entity_containment does not use \
             check/value/path/resource/min_distance/tolerance/\
             grace_frames/exclude_components — it judges entity \
             POSITIONS against the anchored box and folds \
             excursion frames into episodes within window_s",
            rule.name
        )));
    }
}
