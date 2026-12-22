use super::*;

pub(super) fn check(rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    if rule.value.is_some() || rule.path.is_some() || rule.check.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': nodes_in_bounds does not use value/path/check",
            rule.name
        )));
    }
    // Same reserved-surface honesty as above: the
    // resource-rule fields would be silently ignored.
    if rule.resource.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': nodes_in_bounds checks per-entity bounds — \
                 'resource' belongs to resource_check",
            rule.name
        )));
    }

    // Union-or-nothing selector validation, shared grammar-wide:
    // an empty list or blank member rejects at load.
    match rule.target_selector.as_ref() {
        Some(crate::enums::TargetSelector::WithComponent { name }) => {
            if name.trim().is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component name must be non-empty",
                    rule.name
                )));
            }
        }
        Some(crate::enums::TargetSelector::WithComponentAny { names }) => {
            if names.is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component_any list must name at least one component",
                    rule.name
                )));
            }
            for name in names {
                if name.trim().is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': with_component_any names must be non-empty",
                        rule.name
                    )));
                }
            }
        }
        _ => {}
    }

    // The invariant NAME is the finding's TARGET
    // (`invariant_eval` reports `rule=nodes_in_bounds`,
    // `target=inv.name`), while the GLOBAL oracle reports
    // per-entity debug targets that the sweep's
    // fingerprint layer canonicalizes to
    // `nodes_in_bounds:entity`. A name shaped like a bevy
    // entity debug string ("3v1") — or the literal
    // "entity" — would collapse to (or collide with)
    // that canonical key: one regression-file line would
    // then silence two DIFFERENT findings. Reject such
    // names for this rule; component_check names never
    // collapse (different rule string), and
    // finite_transforms has no authored counterpart.
    let name = rule.name.trim();
    let entity_shaped = name == "entity"
        || name.split_once('v').is_some_and(|(idx, gen)| {
            !idx.is_empty()
                && !gen.is_empty()
                && idx.bytes().all(|b| b.is_ascii_digit())
                && gen.bytes().all(|b| b.is_ascii_digit())
        });
    if entity_shaped {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': a nodes_in_bounds name may not look like a bevy \
                 entity — '{name}' would collide with the global oracle's \
                 canonicalized `nodes_in_bounds:entity` fingerprint; pick a \
                 descriptive name",
            rule.name
        )));
    }
    // with_component selectors are supported (resolved
    // dynamically against the game's registry by the
    // driver-loop recorder; unknown or ambiguous type
    // names fail loudly as oracle_error at run time).
}
