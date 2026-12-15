use super::*;

/// Typed-oracle selection is not implemented: any non-None `oracles`
/// value (even an empty list) rejects loudly rather than silently
/// behaving like "all oracles".
pub(super) fn check_oracles(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    // Typed-oracle selection is not implemented. `Some(vec![])` is as
    // much a selection as a populated list (and reads as "none" to a
    // human author) — any non-None value must reject loudly.
    if scenario.oracles.is_some() {
        errors.push(ScenarioError::NotImplemented(
            "oracles selection is not implemented — all registered \
             oracles always run; omit the oracles field"
                .into(),
        ));
    }
}
