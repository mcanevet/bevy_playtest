use super::*;
mod action_effect;
mod component_check;
mod derived_transform;
mod entity_containment;
mod entity_stagnation;
mod eventually_enters;
mod forbidden_region;
mod nodes_in_bounds;
mod occupancy_cap;
mod pairwise_separation;
mod resource_check;
mod spawn_safety;
mod structure_clearance;
mod temporal;
mod tracks;

/// Invariant validation: name discipline, the cross-invariant driver-rate join,
/// foreign-field discipline, and one shape check per rule.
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
    // Cross-invariant rate consistency: one driver leaf has ONE
    // advance rate — two invariants watching the same
    // (driver_resource, driver_path) pair may not declare different
    // `driver_units_per_second` values (a lie about the game's clock
    // either way; the pair with the wrong rate gets silently
    // mis-fit validation). Full paths are compared as full paths —
    // two genuinely different types that merely share a final
    // segment (`a::clock::TickCount` vs `b::TickCount`) are distinct
    // drivers, exactly as runtime resolution treats them; a SHORT
    // name on either side collapses by final segment, since a short
    // name is an unambiguous alias of exactly one registered full
    // path. `my_game::clock::TickCount` and `TickCount` are one
    // driver, not two; two full paths differing anywhere are two. Two FULL paths
    // with the same final segment but different crates/modules are
    // DISTINCT types, however — runtime resolution matches them by
    // full path — so they keep separate keys; final-segment
    // collapsing applies only when a short name is involved on
    // either side.
    let final_segment = |path: &str| path.rsplit("::").next().unwrap_or(path).to_string();
    // Entry (name, path, rate). Full paths must match by full string
    // (distinct modules with the same final segment are distinct
    // types at runtime resolution); a short name on either side
    // makes final-segment comparison the join — mirroring
    // reflect_resource, where a short name IS an unambiguous alias
    // of exactly one full path. The driver PATH keeps every leaf
    // distinct: one resource can drive several leaves.
    let mut declared: Vec<(String, String, f32)> = Vec::new();
    let same_leaf = |a: &str, b: &str| -> bool {
        if a.contains("::") && b.contains("::") {
            a == b
        } else {
            final_segment(a) == final_segment(b)
        }
    };
    // Fields owned by other rules (see `fields`): accepted by the flat
    // struct, they would otherwise be silently ignored.
    for rule in &scenario.invariants {
        errors.extend(
            super::fields::foreign_field_errors(rule)
                .into_iter()
                .map(ScenarioError::Rejected),
        );
    }
    for rule in &scenario.invariants {
        if let Some(rate) = rule.driver_units_per_second {
            let driver_resource = rule
                .driver_resource
                .clone()
                .or_else(|| rule.resource.clone())
                .unwrap_or_default();
            let driver_path = rule.driver_path.clone().unwrap_or_default();
            let prior = declared
                .iter()
                .find(|(name, path, _)| *path == driver_path && same_leaf(name, &driver_resource));
            match prior {
                Some((_, _, existing)) if *existing != rate => {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': driver_units_per_second is {rate} but the same \
                         driver leaf ({driver_resource}.{driver_path}) was already \
                         declared at {existing} units/s — one driver leaf has one rate; \
                         fix the declarations",
                        rule.name
                    )));
                }
                Some(_) => {}
                None => declared.push((driver_resource, driver_path, rate)),
            }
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
        if (rule.after_s.is_some() || rule.before_s.is_some())
            && rule.rule != InvariantRule::EventuallyEnters
        {
            errors.push(ScenarioError::NotImplemented(format!(
                "invariant '{}': time windows (after_s/before_s) are not \
                 supported",
                rule.name
            )));
        }
        // Per-rule field requirements: keep the reserved `value`/
        // `path`/`check` surface honest — accepted for component_check
        // (required there), rejected for nodes_in_bounds (they belong
        // to an unimplemented rule and would silently pass otherwise).
        match rule.rule {
            InvariantRule::ComponentCheck => component_check::check(scenario, rule, errors),
            InvariantRule::NodesInBounds => nodes_in_bounds::check(scenario, rule, errors),
            InvariantRule::ResourceCheck | InvariantRule::StagnantResource => {
                resource_check::check(scenario, rule, errors)
            }
            InvariantRule::PairwiseSeparation => pairwise_separation::check(scenario, rule, errors),
            InvariantRule::StructureClearance => structure_clearance::check(scenario, rule, errors),
            InvariantRule::ForbiddenRegion => forbidden_region::check(scenario, rule, errors),
            InvariantRule::EntityContainment => entity_containment::check(scenario, rule, errors),
            InvariantRule::Tracks => tracks::check(scenario, rule, errors),
            InvariantRule::GrowingSince
            | InvariantRule::Response
            | InvariantRule::Stays
            | InvariantRule::DeclaredReset => temporal::check(scenario, rule, errors),
            InvariantRule::DerivedTransformConsistency => {
                derived_transform::check(scenario, rule, errors)
            }
            InvariantRule::SpawnSafety => spawn_safety::check(scenario, rule, errors),
            InvariantRule::EntityStagnation => entity_stagnation::check(scenario, rule, errors),
            InvariantRule::OccupancyCap => occupancy_cap::check(scenario, rule, errors),
            InvariantRule::EventuallyEnters => eventually_enters::check(scenario, rule, errors),
            InvariantRule::ActionEffect => action_effect::check(scenario, rule, errors),
            InvariantRule::DanglingEntityRef => {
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
