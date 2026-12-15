use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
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
                "invariant '{}': component_check requires \
             'target_selector: {{\"with_component\": {{\"name\": ...}}}}'",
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
    if rule.path.is_none() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': component_check requires 'path' \
                 (a reflect path into the component, e.g. \"translation.z\")",
            rule.name
        )));
    }
    if rule.check.is_none() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': component_check requires 'check' \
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
                "invariant '{}': component_check requires a numeric \
                     'value' to compare against",
                rule.name
            )));
        }
    }
    // Bounds fields belong to nodes_in_bounds only:
    // silently ignoring them here would recreate the
    // accepted-and-ignored reserved-field hole.
    if rule.min_x.is_some()
        || rule.max_x.is_some()
        || rule.min_y.is_some()
        || rule.max_y.is_some()
        || rule.min_z.is_some()
        || rule.max_z.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': component_check does not use bounds \
                 fields (min_x/max_x/min_y/max_y/min_z/max_z) — those \
                 belong to nodes_in_bounds; use 'path'/'check'/'value'",
            rule.name
        )));
    }
    // The eventually deadline must be a judgeable temporal
    // bound: positive, finite, and inside the run. A
    // deadline past the run's end can never elapse, so the
    // check would be unjudgeable, not failed; a
    // non-positive deadline degenerates to "hold at the
    // very first matched frame or never". Same doctrine
    // as liveness.timeout_s and mouse_motion.frame vs
    // total_ticks.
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
                "invariant '{}': eventually_s ({eventually_s}s) exceeds \
                     the run duration ({duration}s) — the deadline can never \
                     elapse within the run, so the check would be \
                     unjudgeable; keep the deadline at or inside the run \
                     window",
                rule.name,
                duration = scenario.duration_s
            )));
        }
    }
    // The resource-rule vocabulary (resource, window_s,
    // driver_resource/driver_path) extends the reserved
    // surface: accepted here, an author would believe a
    // component_check predicates a game-wide resource or
    // expires after window_s — it silently does neither.
    if rule.resource.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': component_check selects entities via \
                 target_selector — 'resource' belongs to resource_check / \
                 stagnant_resource",
            rule.name
        )));
    }
    if rule.window_s.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': component_check has no window — its \
                 predicate must hold every matched frame (or eventually \
                 within 'eventually_s'); 'window_s' belongs to \
                 stagnant_resource, pairwise_separation, or \
                 derived_transform_consistency",
            rule.name
        )));
    }
    if rule.driver_resource.is_some() || rule.driver_path.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': component_check does not use \
                 driver_resource/driver_path — those belong to \
                 stagnant_resource",
            rule.name
        )));
    }
}
