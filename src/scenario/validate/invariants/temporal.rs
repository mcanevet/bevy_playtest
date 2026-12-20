use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // L4 temporal operator (`response`, the family's surviving
    // sibling): a resource-leaf episode rule on the
    // stagnant_resource recorder machinery. Base grammar: a named
    // reflected resource (`resource`), a watched numeric leaf
    // (`path`), and the driver grammar — driver defaults to the
    // frame clock in seconds, both halves or neither.
    if rule.target_selector.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} does not use target_selector — name \
             the resource via the 'resource' field instead (the L4 \
             temporal operator is a resource-leaf rule: game-wide \
             singletons, never per-entity state)",
            rule.name, rule.rule
        )));
        return;
    }
    let Some(resource) = rule.resource.as_deref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} requires 'resource' — the registered \
             resource type name (full path, or an unambiguous short \
             path)",
            rule.name, rule.rule
        )));
        return;
    };
    if resource.trim().is_empty() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': 'resource' must be non-empty",
            rule.name
        )));
    }
    let Some(path) = rule.path.as_deref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} requires 'path' — the reflect path to \
             the numeric watched leaf on the resource (e.g. \
             \"queue.stuck\")",
            rule.name, rule.rule
        )));
        return;
    };
    if path.trim().is_empty() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': 'path' must be non-empty — a blank \
             reflect path resolves the resource root, never a \
             numeric leaf",
            rule.name
        )));
    }
    if rule.min_x.is_some()
        || rule.max_x.is_some()
        || rule.min_y.is_some()
        || rule.max_y.is_some()
        || rule.min_z.is_some()
        || rule.max_z.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} does not use bounds fields — those \
             belong to nodes_in_bounds",
            rule.name, rule.rule
        )));
    }
    if rule.min_distance.is_some() || rule.eventually_s.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} does not use min_distance/eventually_s \
             — the L4 temporal operator is a resource-leaf episode \
             rule; the author's knobs are the operator fields plus \
             the window/driver grammar",
            rule.name, rule.rule
        )));
    }
    // window_s: REQUIRED. The obligation deadline; a windowless
    // temporal obligation is unbounded forever.
    let Some(window_s) = rule.window_s else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} requires 'window_s' — the temporal \
             obligation's horizon in driver-leaf units (default \
             driver: the frame clock, so seconds); a windowless \
             temporal rule is unbounded and unjudgeable",
            rule.name, rule.rule
        )));
        return;
    };
    if !window_s.is_finite() || window_s <= 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': window_s must be a finite number > 0 \
             (got {window_s})",
            rule.name
        )));
        return;
    }
    // Declared-rate fit check: the stagnant_resource arithmetic —
    // a soak the run can never elapse is unjudgeable.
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
                "invariant '{}': window ({window_s} driver units, \
                 {effective_wall_s:.1}s effective) exceeds the run \
                 duration ({duration}s) — a window the run can never \
                 elapse is unjudgeable; shorten window_s, or adjust \
                 driver_units_per_second",
                rule.name,
                duration = scenario.duration_s
            )));
        }
    }
    // Driver fields: both-halves-or-neither, the
    // stagnant_resource doctrine verbatim. NOTE:
    // unlike stagnant_resource, `driver_path` is
    // OPTIONAL here — the frame clock in seconds is
    // the default driver, exactly the pairwise form.
    let has_dr = rule.driver_resource.is_some();
    let has_dp = rule.driver_path.is_some();
    if has_dr != has_dp {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {}'s driver needs both \
             'driver_resource' and 'driver_path' — omit both to \
             soak against the frame clock in seconds",
            rule.name, rule.rule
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
    for field in [rule.driver_resource.as_deref(), rule.driver_path.as_deref()]
        .into_iter()
        .flatten()
    {
        if field.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': '{}' must be non-empty",
                rule.name, field
            )));
        }
    }
    // Operator-specific requirements.
    if rule.check.is_some() || rule.value.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': response does not use \
             check/value — the obligation is declared by \
             'arm_above' and 'drop'",
            rule.name
        )));
    }
    if rule.tolerance.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': response does not use tolerance — a \
             demand has no slack",
            rule.name
        )));
    }
    match rule.arm_above {
        Some(a) if !a.is_finite() => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': arm_above must be a finite \
                 number (got {a})",
                rule.name
            )));
        }
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': response requires \
                 'arm_above' — the arming threshold: demand \
                 is registered when the watched leaf rises \
                 above it",
                rule.name
            )));
        }
        _ => {}
    }
    match rule.drop_amount {
        Some(d) if !d.is_finite() || d <= 0.0 => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': drop must be a finite \
                 number > 0 (got {d}) — the service \
                 obligation's magnitude, in leaf units",
                rule.name
            )));
        }
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': response requires 'drop' — \
                 the amount the watched leaf must fall \
                 within window_s of arming, in leaf units",
                rule.name
            )));
        }
        _ => {}
    }
}
