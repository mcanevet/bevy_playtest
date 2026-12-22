use super::*;

pub(super) fn check(rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // dangling_entity_ref (judgement layer, lifecycle
    // family): name-only surface — the registry IS the
    // selection (every registered game component with
    // reflect data is swept), there is no episode to
    // size, no selector to name, no threshold to pin.
    // EVERY reserved field on this arm is rejected:
    // a knob the harness parses but the rule never
    // reads is a lying authoring surface.
    let mut foreign: Vec<&str> = Vec::new();
    if rule.check.is_some() {
        foreign.push("'check'");
    }
    if rule.value.is_some() {
        foreign.push("'value'");
    }
    if rule.path.is_some() {
        foreign.push("'path'");
    }
    if rule.resource.is_some() {
        foreign.push("'resource'");
    }
    if rule.window_s.is_some() {
        foreign.push("'window_s'");
    }
    if rule.target_selector.is_some() {
        foreign.push("'target_selector'");
    }
    if rule.cross_population_only.is_some() {
        foreign.push("'cross_population_only'");
    }
    if rule.leader_selector.is_some() {
        foreign.push("'leader_selector'");
    }
    if rule.follower_selector.is_some() {
        foreign.push("'follower_selector'");
    }
    if rule.leader_path.is_some() {
        foreign.push("'leader_path'");
    }
    if rule.follower_path.is_some() {
        foreign.push("'follower_path'");
    }
    if rule.min_x.is_some()
        || rule.min_y.is_some()
        || rule.min_z.is_some()
        || rule.max_x.is_some()
        || rule.max_y.is_some()
        || rule.max_z.is_some()
    {
        foreign.push("'min_x/min_y/min_z/max_x/max_y/max_z'");
    }
    if rule.min_distance.is_some() {
        foreign.push("'min_distance'");
    }
    if rule.tolerance.is_some() {
        foreign.push("'tolerance'");
    }
    if rule.eventually_s.is_some() {
        foreign.push("'eventually_s'");
    }
    if rule.spatial_frame.is_some() {
        foreign.push("'spatial_frame'");
    }
    if rule.driver_resource.is_some() {
        foreign.push("'driver_resource'");
    }
    if rule.driver_path.is_some() {
        foreign.push("'driver_path'");
    }
    if rule.driver_units_per_second.is_some() {
        foreign.push("'driver_units_per_second'");
    }
    if rule.arm_above.is_some() {
        foreign.push("'arm_above'");
    }
    if rule.drop_amount.is_some() {
        foreign.push("'drop'");
    }
    if !foreign.is_empty() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': dangling_entity_ref does not use \
             {} — the rule is name-only: the registry is the \
             selection (every registered game component with \
             reflect data is swept), there is no episode to \
             size, no selector to name, no threshold to pin",
            rule.name,
            foreign.join(", "),
        )));
    }
}
