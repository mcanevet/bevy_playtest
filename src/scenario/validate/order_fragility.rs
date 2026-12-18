use super::*;

/// Validate the opt-in order-fragility knobs loudly: the comparison is
/// only honest when schedule execution is single-threaded, time is
/// simulated (no wall-clock), seeds are explicit, and the two-pass
/// mechanisms are not combined ambiguously.
pub(super) fn validate_order_fragility(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    if let Some(seed) = scenario.schedule_shuffle_seed {
        if !scenario.single_threaded {
            errors.push(ScenarioError::Rejected(format!(
                "schedule_shuffle_seed {seed} requires single_threaded: true \
                 (multi-threaded execution does not honor the shuffled \
                 topological order deterministically)"
            )));
        }
    }
    let Some(config) = &scenario.order_fragility else {
        return;
    };
    if !scenario.single_threaded {
        errors.push(ScenarioError::Rejected(
            "order_fragility requires single_threaded: true (the comparison \
             must isolate system order from thread scheduling)"
                .into(),
        ));
    }
    if !scenario.simulated_time {
        errors.push(ScenarioError::Rejected(
            "order_fragility requires simulated_time: true (wall-clock time \
             would make canonical and shuffled runs diverge for reasons \
             other than system order)"
                .into(),
        ));
    }
    if scenario.schedule_shuffle_seed.is_some() {
        errors.push(ScenarioError::Rejected(
            "order_fragility cannot be combined with schedule_shuffle_seed: \
             order_fragility owns the shuffled run(s) and compares against \
             the canonical order; remove schedule_shuffle_seed"
                .into(),
        ));
    }
    if scenario.verify_replay {
        errors.push(ScenarioError::Rejected(
            "order_fragility cannot be combined with verify_replay: run the \
             determinism check and the order-fragility check separately"
                .into(),
        ));
    }
    if config.seeds.is_empty() {
        errors.push(ScenarioError::Rejected(
            "order_fragility.seeds must contain at least one deterministic \
             shuffle seed"
                .into(),
        ));
    }
    const MAX_SEEDS: usize = 32;
    if config.seeds.len() > MAX_SEEDS {
        errors.push(ScenarioError::Rejected(format!(
            "order_fragility.seeds has {} entries; the maximum is {MAX_SEEDS}",
            config.seeds.len()
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    for seed in &config.seeds {
        if !seen.insert(*seed) {
            errors.push(ScenarioError::Rejected(format!(
                "order_fragility.seeds contains duplicate seed {seed}; each \
                 seed is compared once"
            )));
        }
    }
}
