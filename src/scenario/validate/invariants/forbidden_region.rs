use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // Declarative no-go zone: selector-required ('all'
    // would forbid every Transform in the world —
    // walls, camera, UI — from a region, never what an
    // author means; same O(cost) rationale as
    // pairwise's rejection), region required and
    // validated finite, window_s OPTIONAL (present =
    // the fly-by soak: an incursion must LINGER to
    // count, the episode/window doctrine; absent = the
    // instant-fire form: every closed incursion
    // episode is a finding, the one-frame clip counts),
    // driver fields follow window_s (all-or-none: they
    // measure the soak; with none there is nothing to
    // measure) with the same both-halves-or-neither
    // grammar as pairwise (no `resource` to default
    // the host to), allow_if optional (a single
    // registered component name — the
    // legitimate-presence exemption, flip-test
    // discipline mandatory per the proposal).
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
                "invariant '{}': forbidden_region requires \
             'target_selector: {{\"with_component\": {{\"name\": ...}}}}' \
             — the rule judges a named component's entities against \
             the declared region, and 'all' would forbid every \
             Transform in the world (walls, camera, UI) from it",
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
    let Some(region) = rule.region.as_ref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': forbidden_region requires 'region' — \
             an author-declared no-go zone, e.g. \
             {{\"center\": [0.0, 0.5, 0.0], \"half_extents\": [0.4, 1.0, 12.0]}}",
            rule.name
        )));
        return;
    };
    if region.center.iter().any(|c| !c.is_finite()) {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': region center must be finite in \
             every axis (got {:?})",
            rule.name, region.center
        )));
    }
    if region
        .half_extents
        .iter()
        .any(|h| !h.is_finite() || *h <= 0.0)
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': region half_extents must be finite \
             and > 0 in every axis (got {:?}) — a zero-thickness \
             wall is a plane, not a volume; use positive extents",
            rule.name, region.half_extents
        )));
    }
    if let Some(allow_if) = rule.allow_if.as_deref() {
        if allow_if.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'allow_if' must be a non-empty \
                 registered component name — an exemption naming \
                 nothing exempts nothing",
                rule.name
            )));
        }
    }
    // The soak: OPTIONAL. Present = the fly-by soak
    // (incursion episodes shorter than the soak are
    // discarded as transient fly-bys), finite and
    // positive, with the same declared-rate fit
    // arithmetic as pairwise (the window is consumed
    // in driver units; default driver: the frame clock
    // in seconds). ABSENT = the instant-fire form:
    // every closed incursion episode is a finding,
    // with no minimum dwell — the one-frame clip counts
    // exactly as much as a full soak. The driver fields
    // measure a soak, so they require window_s
    // (all-or-none below).
    match rule.window_s {
        None => {
            if rule.driver_resource.is_some()
                || rule.driver_path.is_some()
                || rule.driver_units_per_second.is_some()
            {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': forbidden_region driver fields \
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
    // Driver fields: pairwise's both-halves-or-neither
    // doctrine verbatim — no `resource` to default the
    // host to; omit both to soak against the frame
    // clock in seconds.
    let has_dr = rule.driver_resource.is_some();
    let has_dp = rule.driver_path.is_some();
    if has_dr != has_dp {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': forbidden_region's driver needs \
             both 'driver_resource' and 'driver_path' — unlike \
             stagnant_resource there is no 'resource' to default \
             the host to; omit both to soak against the frame \
             clock in seconds",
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
    if let Some(dp) = rule.driver_path.as_deref() {
        if dp.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'driver_path' must be non-empty — \
                 a blank reflect path resolves the resource root, \
                 never a numeric leaf",
                rule.name
            )));
        }
    }
    if let Some(dr) = rule.driver_resource.as_deref() {
        if dr.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'driver_resource' must be non-empty",
                rule.name
            )));
        }
    }
    // Foreign fields (eventually_s excluded: the
    // generic eventually-mode check above already
    // rejects it — one defect, one error). allow_if and
    // region belong HERE only; other rules reject them
    // via deny_unknown_fields... no — they are fields
    // on Invariant, so each foreign arm must reject
    // them explicitly (the accepted-and-ignored
    // reserved-field hole).
    if rule.check.is_some()
        || rule.value.is_some()
        || rule.path.is_some()
        || rule.resource.is_some()
        || rule.min_x.is_some()
        || rule.max_x.is_some()
        || rule.min_y.is_some()
        || rule.max_y.is_some()
        || rule.min_z.is_some()
        || rule.max_z.is_some()
        || rule.min_distance.is_some()
        || rule.tolerance.is_some()
        || rule.grace_frames.is_some()
        || !rule.exclude_components.is_empty()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': forbidden_region does not use \
             check/value/eventually_s/path/resource/bounds/min_distance/\
             tolerance/grace_frames/exclude_components — it judges \
             entity POSITIONS against the declared region and folds \
             consecutive incursion frames into episodes within \
             window_s",
            rule.name
        )));
    }
}
