use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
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
    if rule.watch_path.is_some() {
        foreign.push("'watch_path'");
    }
    if rule.leaf_where.is_some() {
        foreign.push("'leaf_where'");
    }
    if rule.driver.is_some() {
        foreign.push("'driver'");
    }
    if rule.sampling_s.is_some() {
        foreign.push("'sampling_s'");
    }
    if rule.target_selector.is_some() {
        foreign.push("'target_selector'");
    }
    if rule.region.is_some() {
        foreign.push("'region'");
    }
    if rule.cross_population_only.is_some() {
        foreign.push("'cross_population_only'");
    }
    if rule.restore_to.is_some() {
        foreign.push("'restore_to'");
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
    if !rule.exclude_components.is_empty() {
        foreign.push("'exclude_components'");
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
    if rule.min_distance_from.is_some() {
        foreign.push("'min_distance_from'");
    }
    if rule.tolerance.is_some() {
        foreign.push("'tolerance'");
    }
    if rule.grace_frames.is_some() {
        foreign.push("'grace_frames'");
    }
    if rule.eventually_s.is_some() {
        foreign.push("'eventually_s'");
    }
    if rule.after_s.is_some() {
        foreign.push("'after_s'");
    }
    if rule.before_s.is_some() {
        foreign.push("'before_s'");
    }
    if rule.order_selector.is_some() {
        foreign.push("'order_selector'");
    }
    if rule.warn_only.is_some() {
        foreign.push("'warn_only'");
    }
    if rule.radius.is_some() {
        foreign.push("'radius'");
    }
    if rule.cap.is_some() {
        foreign.push("'cap'");
    }
    if rule.anchor_selector.is_some() {
        foreign.push("'anchor_selector'");
    }
    if rule.anchor_half_extents.is_some() {
        foreign.push("'anchor_half_extents'");
    }
    if rule.must_stay.is_some() {
        foreign.push("'must_stay'");
    }
    if rule.allow_if.is_some() {
        foreign.push("'allow_if'");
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
    if rule.signal_path.is_some() {
        foreign.push("'signal_path'");
    }
    if rule.variant_any.is_some() {
        foreign.push("'variant_any'");
    }
    if rule.margin_component.is_some() {
        foreign.push("'margin_component'");
    }
    if rule.margin_path.is_some() {
        foreign.push("'margin_path'");
    }
    if rule.spawn_only.is_some() {
        foreign.push("'spawn_only'");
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
