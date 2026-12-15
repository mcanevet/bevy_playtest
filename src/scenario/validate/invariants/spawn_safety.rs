use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // The archetype-entry spatial oracle (proposal §1):
    // entities are judged ONCE, at the frame they ENTER
    // the selected archetype — a newborn or a
    // pre-existing entity first acquiring the target
    // component — against anchors snapshotted at the END
    // of the same judging frame. Generation-tracked
    // (id, generation) diff semantics, NOT Added<T>:
    // id reuse can neither forge nor hide an entry.
    // Component-addition is the judged event by
    // default; `spawn_only: true` filters to brand-new
    // (id, generation) pairs.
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
                "invariant '{}': spawn_safety requires \
             'target_selector: {{\"with_component\": {{\"name\": ...}}}}' — \
             the archetype whose entries are judged",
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
    let Some(_anchor) = rule.min_distance_from.as_ref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': spawn_safety requires 'min_distance_from' — \
             the anchor selector (with_component or all) every entering \
             entity must keep min_distance away from",
            rule.name
        )));
        return;
    };
    match rule.min_distance {
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': spawn_safety requires 'min_distance' — \
                 the minimum distance between an entering entity and \
                 every same-frame anchor",
                rule.name
            )));
        }
        Some(d) => {
            if !d.is_finite() || d <= 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': min_distance must be a finite \
                     number > 0 (got {d})",
                    rule.name
                )));
            }
        }
    }
    // The transition frame is judged, never soaked:
    // temporal knobs of every other rule are foreign
    // here. after_s/before_s are ALREADY rejected
    // universally (not-implemented), so they need no
    // arm; eventually_s is likewise left to the
    // generic eventually-mode check above (one
    // defect, one error); window_s/driver/tolerance/
    // grace/exclude/check/value/path/resource/bounds
    // are this rule's foreign surface.
    if rule.window_s.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': spawn_safety does not use window_s — \
             entries are judged once at the transition frame, \
             never folded into episodes",
            rule.name
        )));
    }
    if rule.driver_resource.is_some() || rule.driver_path.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': spawn_safety does not use \
             driver_resource/driver_path — there is no soak and \
             therefore no driver budget to consume",
            rule.name
        )));
    }
    if rule.driver_units_per_second.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': spawn_safety does not use \
             driver_units_per_second — there is no soak and \
             therefore no rate to declare",
            rule.name
        )));
    }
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
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': spawn_safety does not use \
             check/value/path/resource/bounds — it \
             judges entry-frame distance against min_distance, \
             once (tolerance/grace_frames/exclude_components are \
             rejected separately as DTC-only fields)",
            rule.name
        )));
    }
    // Pairwise shares min_distance by design (one
    // threshold field, one meaning: a distance floor);
    // `min_distance_from` is spawn_safety-only —
    // rejected elsewhere via the shared foreign-field
    // loop below.
}
