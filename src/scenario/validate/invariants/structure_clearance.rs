use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // Variable-margin spatial oracle (the v0.27
    // structure_clearance build): selector required,
    // margin half REQUIRED (component + numeric path),
    // variant_any optional but non-empty and non-blank
    // (variant EXISTENCE is probe-time — the registry
    // is not available at load; here only the SHAPE is
    // checkable, but a malformed list is an authoring
    // error caught once), window_s required with the
    // same soak-fit arithmetic as pairwise_separation,
    // driver triple carried verbatim.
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
                "invariant '{}': structure_clearance requires \
             'target_selector: {{\"with_component\": {{\"name\": ...}}}}' \
             — the rule judges pairs among a named component's \
             entities, and 'all' would pairwise every Transform \
             in the world (walls, camera, UI) at O(n²)",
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
    // margin_component: required, non-empty.
    match rule.margin_component.as_deref() {
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': structure_clearance requires \
                 'margin_component' — the registered component \
                 carrying each entity's per-entity clearance \
                 margin (the one-source-of-truth doctrine: the \
                 game stores its hull size where the game owns \
                 retunes)",
                rule.name
            )));
        }
        Some(mc) if mc.trim().is_empty() => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'margin_component' must be non-empty",
                rule.name
            )));
        }
        _ => {}
    }
    // margin_path: required, non-empty.
    match rule.margin_path.as_deref() {
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': structure_clearance requires \
                 'margin_path' — the numeric reflect path on \
                 margin_component holding the entity's margin \
                 (e.g. \"0\" for a newtype HullRadius(f32))",
                rule.name
            )));
        }
        Some(mp) if mp.trim().is_empty() => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'margin_path' must be non-empty \
                 — a blank reflect path resolves the component \
                 root, never a numeric leaf",
                rule.name
            )));
        }
        _ => {}
    }
    // variant_any: optional but never empty, and every
    // entry non-blank. EXISTENCE against the enum's
    // variant list is probe-time (the leaf_where
    // doctrine: a typo must never masquerade as
    // "never matches" for a whole run).
    if let Some(variants) = rule.variant_any.as_deref() {
        if variants.is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'variant_any' must name at least \
                 one variant — an empty list restricts to nothing \
                 and would silently vacuous the whole rule; \
                 omit the field to enumerate every selected \
                 entity",
                rule.name
            )));
        }
        if variants.iter().any(|v| v.trim().is_empty()) {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': every 'variant_any' entry must be \
                 a non-empty variant name",
                rule.name
            )));
        }
    }
    // The soak: required, same arithmetic as
    // pairwise_separation (a run that can never elapse
    // its window judges nothing).
    match rule.window_s {
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': structure_clearance requires \
                 'window_s' — the soak in driver-leaf units \
                 (default driver: the frame clock, so seconds); \
                 episodes shorter than the soak are discarded \
                 as transient fly-bys",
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
    // Driver triple: pairwise's grammar verbatim — both
    // halves or neither (there is no `resource` to
    // default the host to), rate requires the driver.
    let has_dr = rule.driver_resource.is_some();
    let has_dp = rule.driver_path.is_some();
    if has_dr != has_dp {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': structure_clearance's driver needs \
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
    // Foreign predicate/threshold fields: the reserved-
    // field doctrine. A flat min_distance CANNOT
    // express this rule (the whole point — per-entity
    // margins), so accepting one would be a parsed-
    // but-never-read knob.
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
            "invariant '{}': structure_clearance does not use \
             check/value/eventually_s/path/resource/min_distance/bounds \
             — it judges pair DISTANCE against the SUM of the \
             entities' per-entity margins and folds consecutive \
             violating frames into episodes within window_s",
            rule.name
        )));
    }
}
