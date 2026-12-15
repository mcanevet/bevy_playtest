use super::*;
mod action_effect;
mod component_check;
mod dangling_entity_ref;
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
            InvariantRule::DanglingEntityRef => dangling_entity_ref::check(scenario, rule, errors),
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
