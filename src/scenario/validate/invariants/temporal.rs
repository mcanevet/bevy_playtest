use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // L4 temporal family (judgement layer): four
    // resource-leaf operators on the
    // stagnant_resource recorder machinery. Common
    // base: a named reflected resource (`resource`),
    // a watched numeric leaf (`path`), and the
    // verbatim driver grammar — driver defaults to
    // the frame clock in seconds, both halves or
    // neither, driver fields require window_s,
    // windows soak in driver units.
    if let Some(_selector) = rule.target_selector.as_ref() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} does not use target_selector — name \
             the resource via the 'resource' field instead (the L4 \
             temporal operators are resource-leaf rules: game-wide \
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
        || rule.variant_any.is_some()
        || rule.margin_component.is_some()
        || rule.margin_path.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} does not use bounds fields — those \
             belong to nodes_in_bounds",
            rule.name, rule.rule
        )));
    }
    if rule.min_distance.is_some()
        || rule.grace_frames.is_some()
        || !rule.exclude_components.is_empty()
        || rule.region.is_some()
        || rule.allow_if.is_some()
        || rule.eventually_s.is_some()
        || rule.watch_path.is_some()
        || rule.leaf_where.is_some()
        || rule.radius.is_some()
        || rule.cap.is_some()
        || rule.order_selector.is_some()
        || rule.min_distance_from.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': {} does not use \
             min_distance/grace_frames/exclude_components/region/\
             allow_if/eventually_s/watch_path/leaf_where/radius/cap/\
             order_selector/min_distance_from — the L4 temporal \
             operators are resource-leaf episode rules; the author's \
             knobs are the operator fields plus the window/driver \
             grammar",
            rule.name, rule.rule
        )));
    }
    // window_s: REQUIRED for all four. growing_since
    // needs the soak to discard fly-by bobbles;
    // response/stays/declared_reset need the
    // obligation deadline. A windowless temporal
    // obligation is unbounded forever or (for
    // growing_since) unjudgeable against transient
    // noise.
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
    // Declared-rate fit check: the
    // stagnant_resource arithmetic verbatim — a
    // soak the run can never elapse is unjudgeable.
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
    // the default driver, exactly the
    // forbidden_region/pairwise form.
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
    // tolerance: optional on growing_since and
    // declared_reset (the jitter guard / restore
    // slack); foreign on response and stays.
    match rule.rule {
        InvariantRule::GrowingSince | InvariantRule::DeclaredReset => {
            if let Some(tol) = rule.tolerance {
                if !tol.is_finite() || tol < 0.0 {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': tolerance must be a finite \
                         number >= 0 (got {tol})",
                        rule.name
                    )));
                }
            }
        }
        _ => {
            if rule.tolerance.is_some() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': {} does not use tolerance — the \
                     predicate window has no slack; a slightly-out-of-band \
                     sample is an escape by definition",
                    rule.name, rule.rule
                )));
            }
        }
    }
    // Operator-specific requirements.
    match rule.rule {
        InvariantRule::GrowingSince => {
            // growth_since watches a leaf and judges
            // elevation episodes; check/value are the
            // threshold-pin vocabulary and do not
            // ride along.
            if rule.check.is_some() || rule.value.is_some() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': growing_since does not use \
                     check/value — the baseline is OBSERVED (the \
                     pre-growth resting level), never a declared \
                     threshold; declare a resource_check instead if \
                     a flat threshold pin is the intent",
                    rule.name
                )));
            }
        }
        InvariantRule::Response => {
            if rule.check.is_some() || rule.value.is_some() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': response does not use \
                     check/value — the obligation is declared by \
                     'arm_above' and 'drop'",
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
        InvariantRule::Stays => {
            match rule.check {
                Some(crate::enums::CheckOp::Lt)
                | Some(crate::enums::CheckOp::Le)
                | Some(crate::enums::CheckOp::Gt)
                | Some(crate::enums::CheckOp::Ge) => {}
                Some(other) => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': stays requires 'check' to \
                         be one of lt/le/gt/ge — {other} has no \
                         band semantics (a bound, not an equality)",
                        rule.name
                    )));
                }
                None => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': stays requires 'check' \
                         (one of lt/le/gt/ge) — with 'value' it \
                         declares the band the leaf must stay in \
                         once established",
                        rule.name
                    )));
                }
            }
            match rule.value.as_ref() {
                Some(serde_json::Value::Number(n)) => {
                    if n.as_f64().is_none() {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': 'value' must be a finite \
                             number",
                            rule.name
                        )));
                    }
                }
                _ => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': stays requires a numeric \
                         'value' to bound the stays-predicate",
                        rule.name
                    )));
                }
            }
        }
        InvariantRule::DeclaredReset => {
            if rule.check.is_some() || rule.value.is_some() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': declared_reset does not use \
                     check/value — the restore target is declared \
                     by 'restore_to' (optionally relaxed by \
                     'tolerance')",
                    rule.name
                )));
            }
            match rule.signal_path.as_deref() {
                Some(sp) if sp.trim().is_empty() => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': 'signal_path' must be \
                         non-empty — a blank reflect path resolves \
                         the resource root, never a numeric leaf",
                        rule.name
                    )));
                }
                None => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': declared_reset requires \
                         'signal_path' — a numeric leaf on the SAME \
                         resource that the game raises when IT \
                         declares a reset (typically a monotonic \
                         restart counter)",
                        rule.name
                    )));
                }
                _ => {}
            }
            if rule.signal_path.is_some() && rule.signal_path.as_deref() == rule.path.as_deref() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': 'signal_path' must differ from \
                     'path' — a leaf cannot be both the reset signal \
                     and the watched restoration target",
                    rule.name
                )));
            }
            match rule.restore_to {
                Some(r) if !r.is_finite() => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': restore_to must be a finite \
                         number (got {r})",
                        rule.name
                    )));
                }
                None => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': declared_reset requires \
                         'restore_to' — the declared initial value \
                         the watched leaf must return to within \
                         'tolerance' after each signal increment",
                        rule.name
                    )));
                }
                _ => {}
            }
        }
        _ => unreachable!("arm constrained by the match above"),
    }
}
