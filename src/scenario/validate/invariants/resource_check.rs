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
