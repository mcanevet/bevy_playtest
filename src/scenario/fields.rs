//! Which invariant fields belong to which rules.
//!
//! `Invariant` is one flat struct shared by every rule, so a field that
//! belongs to one rule parses fine on any other and would then be
//! silently ignored. [`OWNED`] lists every field that only some rules
//! use, with its owners; [`foreign_field_errors`] rejects such a field
//! on any other rule. A new rule family adds its fields here.
//!
//! Fields shared by many rules (selectors, `path`, `check`, `value`,
//! `window_s`, the driver fields, bounds) are checked by each rule's own
//! validation, which knows whether it requires, allows or rejects them.

use super::Invariant;
use crate::enums::InvariantRule as R;

/// Fields owned by some rules only, with their owners, in the order
/// their errors are reported. The JSON name is used (`drop`, not
/// `drop_amount`).
const OWNED: &[(&str, &[R])] = &[
    // tolerance is shared grammar: tracks' agreement band.
    ("tolerance", &[R::Tracks]),
    ("spatial_frame", &[R::PairwiseSeparation]),
    ("min_distance", &[R::PairwiseSeparation]),
    ("cross_population_only", &[R::PairwiseSeparation]),
    ("arm_above", &[R::Response]),
    ("drop", &[R::Response]),
    ("leader_selector", &[R::Tracks]),
    ("follower_selector", &[R::Tracks]),
    ("leader_path", &[R::Tracks]),
    ("follower_path", &[R::Tracks]),
    (
        "driver_units_per_second",
        &[
            R::StagnantResource,
            R::PairwiseSeparation,
            R::Response,
            R::Tracks,
        ],
    ),
];

/// Whether `inv` sets the field named `field` (a name from [`OWNED`]).
fn is_set(inv: &Invariant, field: &str) -> bool {
    match field {
        "tolerance" => inv.tolerance.is_some(),
        "spatial_frame" => inv.spatial_frame.is_some(),
        "min_distance" => inv.min_distance.is_some(),
        "cross_population_only" => inv.cross_population_only.is_some(),
        "arm_above" => inv.arm_above.is_some(),
        "drop" => inv.drop_amount.is_some(),
        "leader_selector" => inv.leader_selector.is_some(),
        "follower_selector" => inv.follower_selector.is_some(),
        "leader_path" => inv.leader_path.is_some(),
        "follower_path" => inv.follower_path.is_some(),
        "driver_units_per_second" => inv.driver_units_per_second.is_some(),
        _ => unreachable!("field {field} is not in OWNED"),
    }
}

/// "a", "a and b", "a, b and c".
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// One error per group of fields `inv` sets but its rule does not own,
/// grouped by owners: "invariant 't': 'region' is not supported by
/// component_check — this field is not owned by any surviving
/// invariant rule".
pub(super) fn foreign_field_errors(inv: &Invariant) -> Vec<String> {
    let mut groups: Vec<(&[R], Vec<String>)> = Vec::new();
    for &(field, owners) in OWNED {
        if owners.contains(&inv.rule) || !is_set(inv, field) {
            continue;
        }
        let quoted = format!("'{field}'");
        match groups.iter_mut().find(|(o, _)| *o == owners) {
            Some((_, fields)) => fields.push(quoted),
            None => groups.push((owners, vec![quoted])),
        }
    }
    groups
        .into_iter()
        .map(|(owners, fields)| {
            let one = fields.len() == 1;
            let owners: Vec<String> = owners.iter().map(ToString::to_string).collect();
            format!(
                "invariant '{}': {} {} not supported by {} — {} to {} only",
                inv.name,
                fields.join(", "),
                if one { "is" } else { "are" },
                inv.rule,
                if one {
                    "this field belongs"
                } else {
                    "these fields belong"
                },
                and_list(&owners),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every field in OWNED is one `is_set` knows (it panics otherwise).
    #[test]
    fn every_owned_field_is_checkable() {
        let inv: Invariant = serde_json::from_value(serde_json::json!({
            "name": "t", "rule": "nodes_in_bounds"
        }))
        .unwrap();
        for (field, _) in OWNED {
            assert!(!is_set(&inv, field));
        }
    }

    #[test]
    fn pairwise_only_fields_reject_on_every_other_rule() {
        for rule in [
            R::NodesInBounds,
            R::ComponentCheck,
            R::ResourceCheck,
            R::StagnantResource,
            R::Tracks,
            R::Response,
            R::DanglingEntityRef,
        ] {
            let inv: Invariant = serde_json::from_value(serde_json::json!({
                "name": "t",
                "rule": rule.to_string(),
                "min_distance": 0.5,
                "cross_population_only": true,
            }))
            .unwrap();
            let errs = foreign_field_errors(&inv);
            assert_eq!(errs.len(), 1, "{rule}: {errs:?}");
            assert!(
                errs[0].contains("'min_distance'")
                    && errs[0].contains("'cross_population_only'")
                    && errs[0].contains("pairwise_separation only"),
                "{rule}: {errs:?}"
            );
        }
    }

    #[test]
    fn foreign_fields_group_by_owner() {
        let inv: Invariant = serde_json::from_value(serde_json::json!({
            "name": "t", "rule": "pairwise_separation",
            "leader_selector": {"with_component": {"name": "Leader"}},
            "follower_selector": {"with_component": {"name": "Follower"}}
        }))
        .unwrap();
        assert_eq!(
            foreign_field_errors(&inv),
            [
                "invariant 't': 'leader_selector', 'follower_selector' are not supported \
                 by pairwise_separation — these fields belong to tracks only",
            ]
        );
    }
}
