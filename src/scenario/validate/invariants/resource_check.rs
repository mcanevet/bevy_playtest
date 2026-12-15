use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // Shared shape: a named reflected RESOURCE (never a
    // target_selector — the resource universe is keyed by
    // type path, and reusing the component-selector
    // vocabulary here would invite silent misuse).
    if let Some(_selector) = rule.target_selector.as_ref() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} does not use target_selector — name the \
                 resource via the 'resource' field instead (components would \
                 be matched per entity; resources are game-wide singletons)",
            rule.name, rule.rule
        )));
    }
    let Some(resource) = rule.resource.as_deref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} requires 'resource' — the registered \
                 resource type name (full path, or an unambiguous short path)",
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
    if let Some(path) = rule.path.as_deref() {
        if path.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'path' must be non-empty — a blank \
                     reflect path resolves the resource root, never a \
                     numeric leaf",
                rule.name
            )));
        }
    } else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} requires 'path' — the reflect path to the \
                 numeric leaf on the resource (e.g. \"score.home\")",
            rule.name, rule.rule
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
            "invariant '{}': {} does not use bounds fields — those belong \
                 to nodes_in_bounds",
            rule.name, rule.rule
        )));
    }
    // window_s: required for stagnant_resource (the
    // stagnation budget), forbidden elsewhere (it is the
    // rule's only temporal knob). The budget is consumed
    // in DRIVER-LEAF units, so the window is judgeable
    // whenever the driver can advance past it — the old
    // `window_s > duration_s` rejection silently assumed
    // drivers advance at >= 1 unit/second, wrongly
    // rejecting tick counters sized in the author's
    // mental unit.
    let expect_window = rule.rule == InvariantRule::StagnantResource;
    match rule.window_s {
        Some(_window_s) if !expect_window => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': window_s belongs to \
                     stagnant_resource/pairwise_separation/\
                     derived_transform_consistency only",
                rule.name
            )));
        }
        Some(window_s) => {
            if !window_s.is_finite() || window_s <= 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': window_s must be a finite number > 0 \
                         (got {window_s})",
                    rule.name
                )));
            }
            // Declared-rate fit check: only when the
            // author states the driver's unit is the
            // load-time arithmetic honest. Omitted → the
            // post-run elision audit judges instead; no
            // duration-coupled rejection at all.
            if let Some(rate) = rule.driver_units_per_second {
                if !rate.is_finite() || rate <= 0.0 {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': driver_units_per_second must be a \
                             finite number > 0 (got {rate})",
                        rule.name
                    )));
                    // Unusable rate: skip the fit
                    // arithmetic rather than emitting a
                    // second, spurious "= inf" error for
                    // the same defect in this lint pass.
                } else {
                    let effective_wall_s = (window_s / rate) as f64;
                    if effective_wall_s > scenario.duration_s as f64 {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': window ({window_s} driver units at \
                                 declared {rate} units/s = {effective_wall_s:.1}s) \
                                 exceeds the run duration ({duration}s) — either \
                                 the window or the declared rate makes it \
                                 unjudgeable; check driver_units_per_second",
                            rule.name,
                            duration = scenario.duration_s
                        )));
                    }
                }
            }
        }
        None if expect_window => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': stagnant_resource requires 'window_s' — the \
                     maximum number of driver-leaf units the watched leaf may \
                     stay constant before the invariant fires",
                rule.name
            )));
        }
        None => {}
    }
    // driver_units_per_second: stagnant_resource-only
    // surface (the rate declaration is meaningful only
    // for the rule whose budget is consumed in driver
    // units).
    if rule.driver_units_per_second.is_some() && !expect_window {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': driver_units_per_second belongs to \
                 stagnant_resource only",
            rule.name
        )));
    }
    // resource_check-only: the predicate triple
    // (path/check/value), same requirements as
    // component_check. stagnant_resource uses `path` as
    // the WATCHED leaf and rejects the predicate fields:
    // its verdict is "changed within window_s?", never a
    // threshold comparison.
    match rule.rule {
        InvariantRule::ResourceCheck => {
            if rule.check.is_none() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': resource_check requires 'check' \
                         (one of lt/le/gt/ge/equals/ne)",
                    rule.name
                )));
            }
            match rule.value.as_ref() {
                Some(serde_json::Value::Number(n)) => {
                    if n.as_f64().is_none() {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': 'value' must be a finite number",
                            rule.name
                        )));
                    }
                }
                _ => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': resource_check requires a numeric \
                             'value' to compare against",
                        rule.name
                    )));
                }
            }
            if rule.driver_resource.is_some() || rule.driver_path.is_some() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': resource_check does not use \
                         driver_resource/driver_path — those belong to \
                         stagnant_resource",
                    rule.name
                )));
            }
            // Resource-check deadline judgeability: same
            // doctrine as component_check's eventually_s.
            if let Some(eventually_s) = rule.eventually_s {
                if !eventually_s.is_finite() || eventually_s <= 0.0 {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': eventually_s must be a finite \
                             number > 0 (got {eventually_s})",
                        rule.name
                    )));
                }
                if eventually_s > scenario.duration_s {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': eventually_s ({eventually_s}s) \
                             exceeds the run duration ({duration}s) — the \
                             deadline can never elapse within the run, so the \
                             check would be unjudgeable; keep the deadline at \
                             or inside the run window",
                        rule.name,
                        duration = scenario.duration_s
                    )));
                }
            }
        }
        InvariantRule::StagnantResource => {
            if rule.check.is_some() || rule.value.is_some() || rule.eventually_s.is_some() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': stagnant_resource does not use \
                         check/value/eventually_s — it watches whether the \
                         leaf changes within window_s, never a threshold",
                    rule.name
                )));
            }
            match rule.driver_path.as_deref() {
                None => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': stagnant_resource requires \
                         'driver_path' — the reflect path to the numeric \
                         driver leaf (on 'resource' by default, or on \
                         'driver_resource') that must strictly advance for \
                         the stagnation window to accumulate",
                        rule.name
                    )));
                }
                Some(dp) if dp.trim().is_empty() => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': 'driver_path' must be non-empty — \
                             a blank reflect path resolves the resource root, \
                             never a numeric leaf",
                        rule.name
                    )));
                }
                _ => {}
            }
            if let Some(dr) = rule.driver_resource.as_deref() {
                if dr.trim().is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': 'driver_resource' must be non-empty \
                             — omit it to default the driver to 'resource'",
                        rule.name
                    )));
                }
            }
            if rule.driver_resource.is_some() && rule.driver_resource == rule.resource {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': driver_resource is redundant when it \
                         names the same resource as 'resource' — omit it \
                         (the driver leaf defaults to the same resource)",
                    rule.name
                )));
            }
        }
        _ => unreachable!("arm constrained by the match above"),
    }
}
