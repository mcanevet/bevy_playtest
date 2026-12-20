use super::*;

/// Settle prelude validation (issue #299): hard rejects for the
/// `settle_assets` / `settle_deadline_s` surface. Every rejection is
/// load-bearing — the schema docs name each one.
pub(super) fn validate_settle(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    // A deadline without the prelude is a stray field: reject rather
    // than silently ignore.
    if scenario.settle_deadline_s.is_some() && !scenario.settle_assets {
        errors.push(ScenarioError::Rejected(
            "settle_deadline_s requires settle_assets: true (there is no \
             settle phase to bound without the prelude)"
                .into(),
        ));
    }
    if !scenario.settle_assets {
        return;
    }
    // The prelude installs a ZERO simulated-time delta for its
    // updates; against a wall-clock soak (`simulated_time: false`)
    // the frozen delta is meaningless and the settle semantics
    // undefined. Reject instead of guessing.
    if !scenario.simulated_time {
        errors.push(ScenarioError::Rejected(
            "settle_assets requires simulated_time: true — the zero-delta \
             settle prelude cannot bound a wall-clock soak (the settle \
             updates would run at full real-time pace while the \
             simulated clock stands still)"
                .into(),
        ));
    }
    // Order-fragility paths mutate schedule order and compare
    // per-frame digest series ACROSS the run; settle update counts
    // and settle-era world changes would contaminate that
    // comparison. Out of scope (documented as future compatibility).
    if scenario.schedule_shuffle_seed.is_some() {
        errors.push(ScenarioError::Rejected(
            "settle_assets cannot be combined with schedule_shuffle_seed \
             (the order comparison spans the settle window)"
                .into(),
        ));
    }
    if scenario.order_fragility.is_some() {
        errors.push(ScenarioError::Rejected(
            "settle_assets cannot be combined with order_fragility (the \
             canonical-vs-shuffled digest comparison spans the settle \
             window)"
                .into(),
        ));
    }
    // Deadline bounds: finite, positive, capped. The deadline is a
    // cooperative runaway guard (checked between settle updates), not
    // a soak budget.
    let deadline = scenario
        .settle_deadline_s
        .unwrap_or(crate::settle::DEFAULT_SETTLE_DEADLINE_S);
    if !deadline.is_finite() || deadline <= 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "settle_deadline_s must be finite and > 0, got {deadline}"
        )));
    } else if deadline > crate::settle::MAX_SETTLE_DEADLINE_S {
        errors.push(ScenarioError::Rejected(format!(
            "settle_deadline_s {} exceeds the maximum of {} (the deadline \
             is a runaway guard, not a soak budget)",
            deadline,
            crate::settle::MAX_SETTLE_DEADLINE_S
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scenario(json: &str) -> Scenario {
        serde_json::from_str(json).expect("parse scenario")
    }

    fn settle(json: &str) -> Scenario {
        scenario(&format!(
            r#"{{"bot":{{"type":"scripted","key_presses":[{{"key":"KeyW","frame":1}}]}},"duration_s":1.0,{json}}}"#
        ))
    }

    #[test]
    fn settle_plus_simulated_time_passes_validation() {
        let s = settle(r#""settle_assets": true"#);
        assert_eq!(super::validate_settle(&s, &mut Vec::new()), ());
        assert_eq!(
            s.settle_deadline(),
            crate::settle::DEFAULT_SETTLE_DEADLINE_S
        );
    }

    #[test]
    fn settle_requires_simulated_time() {
        let mut s = settle(r#""settle_assets": true"#);
        s.simulated_time = false;
        let mut errors = Vec::new();
        super::validate_settle(&s, &mut errors);
        assert!(errors
            .iter()
            .any(|e| e.to_string().contains("requires simulated_time")));
    }

    #[test]
    fn deadline_without_settle_rejects() {
        let s = settle(r#""settle_deadline_s": 10.0"#);
        let mut errors = Vec::new();
        super::validate_settle(&s, &mut errors);
        assert!(errors
            .iter()
            .any(|e| e.to_string().contains("requires settle_assets")));
    }

    #[test]
    fn deadline_bounds_reject() {
        for deadline in [0.0, -1.0, f64::NAN, f64::INFINITY, 301.0] {
            let mut s = settle(r#""settle_assets": true"#);
            s.settle_deadline_s = Some(deadline);
            let mut errors = Vec::new();
            super::validate_settle(&s, &mut errors);
            assert!(!errors.is_empty(), "deadline {deadline} must reject");
        }
    }
}
