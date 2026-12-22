use super::*;

/// Offline (registry-free) shape checks for the ensure section
/// (design memo sec. 13.2/13.4): empty entry list and duplicate
/// entry names. Registry-dependent rejections (unknown component,
/// ambiguous short name, hydration shape, the component-in-resource-
/// slot noun mismatch) live in the stage-2 lint probe and run-start
/// resolution, both belt-and-braced here.
pub(crate) fn validate_ensure(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    let Some(ensure) = &scenario.ensure else {
        return;
    };
    #[cfg(not(feature = "ensure"))]
    {
        errors.push(ScenarioError::Rejected(format!(
            "scenario authors an ensure section with {} entry/entries, but this \
             bevy_playtest build lacks the `ensure` feature: world-state seeding \
             is quarantined (non-default) and compiled out; enable the feature \
             explicitly or remove the ensure section",
            ensure.entries.len()
        )));
        return;
    }
    #[cfg(feature = "ensure")]
    {
        if ensure.entries.is_empty() {
            errors.push(ScenarioError::Rejected(
                "ensure.entries is empty — a present-but-empty ensure section is a \
             typo signal; remove the ensure key or declare at least one entry"
                    .into(),
            ));
            return;
        }
        // Scenario-unique stable keys (Q4): duplicates reject, naming
        // BOTH entries (the R2-1 clarification — one finding per
        // duplicate, not one per set).
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (idx, entry) in ensure.entries.iter().enumerate() {
            if !seen.insert(entry.name.as_str()) {
                errors.push(ScenarioError::Rejected(format!(
                    "ensure entry {idx} ('{}') duplicates an earlier entry name — \
                 ensure entry names must be scenario-unique stable keys (Q4); \
                 both the first '{}' and this entry must be renamed",
                    entry.name, entry.name
                )));
            }
        }
    }
}
