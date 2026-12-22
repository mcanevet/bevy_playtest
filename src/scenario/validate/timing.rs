use super::*;

const MAX_TOTAL_TICKS: u64 = 10_000_000;

/// Checked conversion of a duration in seconds to a ceiling tick count.
/// Returns `None` for non-finite/negative values and for products that
/// do not fit in a `u64` (instead of saturating to `u64::MAX`).
pub(crate) fn seconds_to_ticks_ceil(seconds: f32, tps: u32) -> Option<u64> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let ticks = seconds * tps as f32;
    if !ticks.is_finite() || ticks < 0.0 {
        return None;
    }
    let ceil = ticks.ceil();
    // `u64::MAX as f32` rounds to 2^64; reject at/beyond that boundary,
    // where a cast would saturate to u64::MAX.
    if ceil >= u64::MAX as f32 {
        return None;
    }
    Some(ceil as u64)
}

/// Time-domain checks on the authored scenario: tps, duration, the
/// Time<Virtual> max_delta clamp, compute-DoS caps, and the liveness
/// timeout knobs.
pub(super) fn validate_timing_and_liveness(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    if scenario.tps < 1 {
        errors.push(ScenarioError::Rejected("tps must be >= 1".into()));
    }
    if !scenario.duration_s.is_finite() || scenario.duration_s <= 0.0 {
        errors.push(ScenarioError::Rejected(
            "duration_s must be finite and > 0".into(),
        ));
    }
    // Compute-DoS caps: a hostile scenario with huge tps/duration could
    // otherwise hang the harness or exhaust memory.
    const MAX_TPS: u32 = 1_000;
    const MAX_DURATION_S: f32 = 3_600.0;
    if scenario.tps > MAX_TPS {
        errors.push(ScenarioError::Rejected(format!(
            "tps {} exceeds the maximum of {MAX_TPS}",
            scenario.tps
        )));
    }
    // Time<Virtual> clamps incoming deltas to max_delta (250ms default) —
    // a manual frame duration above that silently distorts dt. Reject.
    if scenario.simulated_time && 1.0 / scenario.tps as f64 > 0.250 {
        errors.push(ScenarioError::Rejected(format!(
            "simulated_time frame duration {:.3}s (tps {}) exceeds the \
             Time<Virtual> max_delta clamp (0.250s) — dt would be silently \
             distorted; raise tps above 4",
            1.0 / scenario.tps as f64,
            scenario.tps
        )));
    }
    if scenario.duration_s > MAX_DURATION_S {
        errors.push(ScenarioError::Rejected(format!(
            "duration_s {} exceeds the maximum of {MAX_DURATION_S}",
            scenario.duration_s
        )));
    }
    // Reject NaN/negative liveness timeouts — they silently disable
    // frozen_world detection (timeout_frames 0).
    if !scenario.liveness.timeout_s.is_finite() || scenario.liveness.timeout_s <= 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.timeout_s must be finite and > 0, got {}",
            scenario.liveness.timeout_s
        )));
    }
    // Liveness timeout must fit inside the run: a timeout beyond the
    // duration can never trigger and also catches absurdly large values
    // like 1e30 before any tick conversion.
    if scenario.liveness.timeout_s > scenario.duration_s {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.timeout_s {} exceeds duration_s {} — the timeout \
             can never elapse within the run",
            scenario.liveness.timeout_s, scenario.duration_s
        )));
    }
    // A timeout SMALLER than one frame gives timeout_frames 0 (cast
    // truncates) — frozen_world silently disabled. Reject up front;
    // this is separate from the ceil-based overflow conversion below.
    let timeout_frames_float = scenario.liveness.timeout_s * scenario.tps as f32;
    if timeout_frames_float.is_finite() && timeout_frames_float < 1.0 {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.timeout_s {} is shorter than one frame at tps {} \
             (frozen-world detection would be silently disabled)",
            scenario.liveness.timeout_s, scenario.tps
        )));
    }
    if seconds_to_ticks_ceil(scenario.liveness.timeout_s, scenario.tps).is_none() {
        errors.push(ScenarioError::Rejected(format!(
            "liveness.timeout_s {} cannot be represented as a tick count at tps {}",
            scenario.liveness.timeout_s, scenario.tps
        )));
    }
    if scenario.schedule_shuffle_seed.is_some() && !scenario.single_threaded {
        errors.push(ScenarioError::Rejected(
            "schedule_shuffle_seed requires single_threaded: true — the \
             executor must respect the shuffled topological order"
                .into(),
        ));
    }
    // The liveness mode knob is not implemented: "off" must reject
    // loudly instead of silently behaving like real_time.
    if scenario.liveness.mode == LivenessMode::Off {
        errors.push(ScenarioError::NotImplemented(
            "liveness.mode 'off' is not implemented — the liveness oracle \
             always runs; widen timeout_s to accommodate quiet phases"
                .into(),
        ));
    }
}

/// Compute the total tick budget and enforce the compute-DoS cap.
pub(super) fn check_total_ticks(scenario: &Scenario, errors: &mut Vec<ScenarioError>) -> u64 {
    let Some(total_ticks) = seconds_to_ticks_ceil(scenario.duration_s, scenario.tps) else {
        errors.push(ScenarioError::Rejected(format!(
            "duration_s {} x tps {} cannot be represented as a tick count",
            scenario.duration_s, scenario.tps
        )));
        return 0;
    };
    if total_ticks > MAX_TOTAL_TICKS {
        errors.push(ScenarioError::Rejected(format!(
            "total ticks ({total_ticks}) exceed the maximum of {MAX_TOTAL_TICKS} \
             (duration_s {} x tps {})",
            scenario.duration_s, scenario.tps
        )));
    }
    total_ticks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_seconds_to_ticks_rejects_overflow_boundaries() {
        assert_eq!(seconds_to_ticks_ceil(0.0, 60), Some(0));
        assert_eq!(seconds_to_ticks_ceil(0.2, 60), Some(12));
        assert!(seconds_to_ticks_ceil(1e15, 1000).is_some());
        assert!(seconds_to_ticks_ceil(1e16, 1000).is_some());
        assert_eq!(seconds_to_ticks_ceil(2e16, 1000), None);
        assert_eq!(seconds_to_ticks_ceil(1e30, 60), None);
        assert_eq!(seconds_to_ticks_ceil(f32::MAX, 1000), None);
        assert_eq!(seconds_to_ticks_ceil(f32::NAN, 60), None);
        assert_eq!(seconds_to_ticks_ceil(-1.0, 60), None);
    }
}
