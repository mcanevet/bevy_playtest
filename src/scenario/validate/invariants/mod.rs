use super::*;
mod component_check;
mod nodes_in_bounds;
mod resource_check;

/// Invariant validation: name discipline and one shape check per rule.
pub(super) fn check_invariants(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    // Invariant names key the eventual-state and dedup tables —
    // duplicates would silently shadow each other.
    let mut seen = HashSet::new();
    for rule in &scenario.invariants {
        // The name is the finding's target, and the target is half of
        // a seed-sweep fingerprint line: `#` starts a comment there and
        // a line break splits the line, so such a finding could never
        // be recorded (or would silently match another invariant).
        if rule.name.contains(['#', '\n', '\r']) {
            errors.push(ScenarioError::Rejected(format!(
                "invariant name {:?} may not contain '#' or a line break \
                 (it is the finding target in seed-sweep regression files)",
                rule.name
            )));
        }
        if !seen.insert(rule.name.as_str()) {
            errors.push(ScenarioError::Rejected(format!(
                "duplicate invariant name '{}' — names must be unique",
                rule.name
            )));
        }
    }
    for rule in &scenario.invariants {
        if rule.eventually_s.is_some()
            && !matches!(
                rule.rule,
                InvariantRule::ComponentCheck | InvariantRule::ResourceCheck
            )
        {
            errors.push(ScenarioError::NotImplemented(format!(
                "invariant '{}': eventually mode is only supported for component_check \
                 and resource_check",
                rule.name
            )));
        }
        // Per-rule field requirements: keep the reserved `value`/
        // `path`/`check` surface honest — accepted for component_check
        // (required there), rejected for nodes_in_bounds (they belong
        // to an unimplemented rule and would silently pass otherwise).
        match rule.rule {
            InvariantRule::ComponentCheck => component_check::check(scenario, rule, errors),
            InvariantRule::NodesInBounds => nodes_in_bounds::check(rule, errors),
            InvariantRule::ResourceCheck => resource_check::check(scenario, rule, errors),
        }
    }
    for rule in &scenario.invariants {
        let bound_pairs = [
            (rule.min_x, rule.max_x, "x"),
            (rule.min_y, rule.max_y, "y"),
            (rule.min_z, rule.max_z, "z"),
        ];
        for (min, max, axis) in bound_pairs {
            if let (Some(lo), Some(hi)) = (min, max) {
                if lo > hi {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}' has min_{} ({}) > max_{} ({})",
                        rule.name, axis, lo, axis, hi
                    )));
                }
            }
        }
    }
}
