use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // Agreement/relative-frame family, rung 2 — the
    // differential relation. A follower entity's
    // numeric leaf must agree with a leader entity's
    // numeric leaf within `tolerance`, judged per
    // frame; disagreement frames fold into episodes
    // soaked by window_s (the legal-lag budget). The
    // self-pair form (follower and leader the same
    // entity, leaves differing) is first-class: it
    // is the pile discriminator's native shape
    // (composed axis tracks local axis).
    let leader_name_names: Vec<String> = match rule.leader_selector.as_ref() {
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
                "invariant '{}': tracks requires \
             'leader_selector: {{\"with_component\": {{\"name\": ...}}}}' \
             — the reference entities whose leaf the followers must \
             agree with; 'all' is not offered (an unbounded leader \
             set is a cost hole and a vacuity trap: closest-leader \
             pooling would have to judge every follower against \
             every Transform in the world)",
                rule.name
            )));
            return;
        }
    };
    for leader_name in &leader_name_names {
        if leader_name.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': leader_selector names must be non-empty",
                rule.name
            )));
        }
    }
    if rule.follower_selector.is_none() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': tracks requires 'follower_selector' — \
             the JUDGED entities ({})",
            rule.name,
            if rule.leader_selector.is_some() {
                "'all' is allowed here: 'everything must track the \
                 leader' is a legitimate wide demand"
            } else {
                ""
            }
        )));
        return;
    }
    for (label, path) in [
        ("leader_path", rule.leader_path.as_deref()),
        ("follower_path", rule.follower_path.as_deref()),
    ] {
        match path {
            Some(p) if p.trim().is_empty() => {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': '{label}' must be non-empty — a \
                     blank path resolves the entity root, never a \
                     numeric leaf",
                    rule.name
                )));
            }
            None => {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': tracks requires '{label}' — the \
                     numeric reflect path to the {} leaf (resolved \
                     per entity: selector component first, Transform \
                     fallback), e.g. \"translation.x\"",
                    rule.name,
                    if label == "leader_path" {
                        "leader"
                    } else {
                        "follower"
                    }
                )));
            }
            _ => {}
        }
    }
    let Some(tol) = rule.tolerance else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': tracks requires 'tolerance' — the \
             agreement band; required because any default would \
             silently author a band the game never chose (the \
             must_stay doctrine)",
            rule.name
        )));
        return;
    };
    if !tol.is_finite() || tol < 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': tolerance must be a finite number \
             >= 0 (got {tol}) — the agreement band cannot be \
             negative and NaN never agrees with anything",
            rule.name
        )));
    }
    // window_s is OPTIONAL (absent = instant-fire: every
    // closed disagreement episode is a finding). The
    // driver triple rides the forbidden_window grammar
    // verbatim: both halves or neither, driver fields
    // require window_s, soaks measured in driver units.
    match rule.window_s {
        None => {
            if rule.driver_resource.is_some()
                || rule.driver_path.is_some()
                || rule.driver_units_per_second.is_some()
            {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': tracks driver fields need \
                     'window_s' — they measure the soak (the \
                     legal-lag budget), and without a window there \
                     is nothing to measure; omit them for the \
                     instant-fire form",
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
            let has_dr = rule.driver_resource.is_some();
            let has_dp = rule.driver_path.is_some();
            if has_dr != has_dp {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': 'driver_resource' and \
                     'driver_path' are both halves of one driver \
                     declaration — declare both or neither (the \
                     default driver is the frame clock, seconds)",
                    rule.name
                )));
            }
            let effective_wall_s = match rule.driver_units_per_second {
                Some(rate) => {
                    if !rate.is_finite() || rate <= 0.0 {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': driver_units_per_second \
                             must be a finite number > 0 (got {rate})",
                            rule.name
                        )));
                        None
                    } else {
                        Some(window_s / rate)
                    }
                }
                None => Some(window_s),
            };
            if let Some(wall) = effective_wall_s {
                if wall > scenario.duration_s {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': window_s {window_s} (driver \
                         units) exceeds the run's duration_s {} — \
                         an episode that could never soak would \
                         never fire",
                        rule.name, scenario.duration_s
                    )));
                }
            }
        }
    }
    // Foreign fields: the reserved surface of other
    // rules must not ride along silently.
    if rule.resource.is_some()
        || rule.path.is_some()
        || rule.check.is_some()
        || rule.value.is_some()
        || rule.target_selector.is_some()
        || rule.anchor_selector.is_some()
        || rule.anchor_half_extents.is_some()
        || rule.must_stay.is_some()
        || rule.arm_above.is_some()
        || rule.drop_amount.is_some()
        || rule.signal_path.is_some()
        || rule.restore_to.is_some()
        || rule.min_distance.is_some()
        || rule.radius.is_some()
        || rule.cap.is_some()
        || rule.grace_frames.is_some()
        || !rule.exclude_components.is_empty()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': tracks does not use the \
             resource/predicate/bounds/anchor/L4 vocabulary \
             (resource, path, check, value, target_selector, \
             anchor_selector, anchor_half_extents, must_stay, \
             arm_above, drop, signal_path, restore_to, \
             min_distance, radius, cap, grace_frames, \
             exclude_components) — its authoring surface is \
             leader_selector, follower_selector, leader_path, \
             follower_path, tolerance, window_s and the driver \
             triple",
            rule.name
        )));
    }
}
