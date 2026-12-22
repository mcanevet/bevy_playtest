use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // Spatial rule: selector-required (the rule is
    // meaningless over an unbounded entity set),
    // min_distance required and positive, window_s
    // REQUIRED as the fly-by soak (rejecting the
    // instant-fire form at load is cheaper than a
    // finding explaining ε semantics post-run),
    // driver fields allowed (the driver-unit soak
    // grammar carries over from stagnant_resource
    // — when no driver is declared, the frame
    // clock in seconds is the default).
    //
    // Evaluation (the driver-loop episode recorder)
    // ships alongside this grammar: the recorder
    // selects via the same registration machinery,
    // enumerates pairs among the selector's
    // Transform-carrying entities, folds violating
    // frames into episodes, and judges each closed
    // episode against window_s in driver units.
    let selector_ok = match rule.target_selector.as_ref() {
        Some(crate::enums::TargetSelector::WithComponent { name }) => {
            if name.trim().is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component name must be non-empty",
                    rule.name
                )));
            }
            true
        }
        Some(crate::enums::TargetSelector::WithComponentAny { names }) => {
            // Union-or-nothing at load: no names, no rule.
            if names.is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component_any list must name \
                         at least one component",
                    rule.name
                )));
            }
            // The pairwise membership mask is a u32 bit per
            // named population (the cross_population_only
            // discriminator): a longer union would shift
            // overflow - loud at load, never a silently
            // aliased mask (review round-1 NG-2).
            if names.len() > 32 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component_any lists at most \
                         32 members on pairwise_separation - the \
                         population mask is one u32 bit per member",
                    rule.name
                )));
            }
            for name in names {
                if name.trim().is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': with_component_any names must \
                             be non-empty",
                        rule.name
                    )));
                }
            }
            true
        }
        _ => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': pairwise_separation requires \
                     a with_component or with_component_any \
                     target_selector — the rule judges pairs among \
                     named components' entities, and 'all' would \
                     pairwise every Transform in the world (walls, \
                     camera, UI) at n·(n−1)/2 pairs per frame (O(n²))",
                rule.name
            )));
            false
        }
    };
    if selector_ok
        && rule.cross_population_only.unwrap_or(false)
        && !matches!(
            rule.target_selector,
            Some(crate::enums::TargetSelector::WithComponentAny { .. })
        )
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': cross_population_only is valid only \
                 with a with_component_any target_selector — a \
                 single population has no other population to cross \
                 with, and every pair would be silently skipped",
            rule.name
        )));
    }
    match rule.min_distance {
        Some(d) if !d.is_finite() || d <= 0.0 => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': min_distance must be a finite \
                     number > 0 (got {d}) — ε semantics: this is \
                     \"coincident bodies\", so a zero-or-negative \
                     threshold fires only on exact overlap",
                rule.name
            )));
        }
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': pairwise_separation requires \
                     'min_distance' — the ε below which two selected \
                     entities count as coincident",
                rule.name
            )));
        }
        _ => {}
    }
    // The soak: required (a rule with no soak
    // fires on any single contact frame), must be
    // finite and positive, and — unlike
    // stagnant_resource — the DECLARED-RATE fit
    // check shares the same arithmetic because
    // the window is consumed in the same driver
    // units (default: seconds).
    match rule.window_s {
        None => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': pairwise_separation requires \
                     'window_s' — the soak in driver-leaf units \
                     (default driver: the frame clock, so seconds); \
                     episodes shorter than the soak are discarded \
                     as transient fly-bys",
                rule.name
            )));
        }
        Some(window_s) => {
            if !window_s.is_finite() || window_s <= 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': window_s must be a finite \
                         number > 0 (got {window_s})",
                    rule.name
                )));
            }
            // Declared-rate fit check: same doctrine and
            // arithmetic as stagnant_resource — a soak
            // the run can never elapse is unjudgeable,
            // rejected at load rather than discovered
            // post-run. With no driver declared the soak
            // is consumed in frame-clock seconds, so the
            // fit check applies at 1 unit/s: the window
            // compares straight against duration_s
            // (mirrors liveness.progress's unelapsed-
            // window rejection). Without it, an over-long
            // window silently discards every episode as
            // a sub-soak fly-by — a run that proves
            // nothing.
            let effective_wall_s = match rule.driver_units_per_second {
                Some(rate) => {
                    if !rate.is_finite() || rate <= 0.0 {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': driver_units_per_second must be a \
                                 finite number > 0 (got {rate})",
                            rule.name
                        )));
                        None
                    } else {
                        Some((window_s / rate) as f64)
                    }
                }
                None => Some(window_s as f64),
            };
            if let Some(effective_wall_s) = effective_wall_s {
                if effective_wall_s > scenario.duration_s as f64 {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': soak window ({window_s} driver units, \
                             {effective_wall_s:.1}s effective) exceeds the run \
                             duration ({duration}s) — a soak the run can never \
                             elapse is unjudgeable; shorten window_s, or adjust \
                             driver_units_per_second",
                        rule.name,
                        duration = scenario.duration_s
                    )));
                }
            }
        }
    }
    // Driver fields carry stagnant_resource's grammar
    // when declared — with one structural difference:
    // pairwise has no `resource` to default the driver
    // host to, so a driver declaration must name BOTH
    // halves (host resource + numeric leaf) or neither.
    let has_dr = rule.driver_resource.is_some();
    let has_dp = rule.driver_path.is_some();
    if has_dr != has_dp {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': pairwise_separation's driver needs \
                 both 'driver_resource' and 'driver_path' — unlike \
                 stagnant_resource there is no 'resource' to default \
                 the host to; omit both to soak against the frame \
                 clock in seconds",
            rule.name
        )));
    }
    // A declared rate with no driver declared at all is a
    // contradiction: the implicit driver is the FRAME
    // CLOCK at 1 unit/s by definition, so accepting a
    // rate would mis-validate the soak fit below (the
    // window judged in the author's fake units, not the
    // real seconds). The rejection also keeps the rate
    // out of the run: a driverless rate would otherwise
    // enter the one-leaf-one-rate join (which runs
    // before this arm) keyed on an empty ("","") leaf.
    if rule.driver_units_per_second.is_some() && !(has_dr && has_dp) {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': driver_units_per_second needs the \
                 driver declared ('driver_resource' + 'driver_path') — \
                 the default frame-clock driver is seconds by \
                 definition and has no declarable rate",
            rule.name
        )));
    }
    if let Some(dp) = rule.driver_path.as_deref() {
        if dp.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'driver_path' must be non-empty — \
                     a blank reflect path resolves the resource root, \
                     never a numeric leaf",
                rule.name
            )));
        }
    }
    if let Some(dr) = rule.driver_resource.as_deref() {
        if dr.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'driver_resource' must be non-empty",
                rule.name
            )));
        }
    }
    // Predicate/threshold fields belong to other
    // rules; silently accepting them would
    // recreate the accepted-and-ignored
    // reserved-field hole. (eventually_s is NOT
    // gated here: the generic eventually-mode check
    // above already rejects it with its own
    // message — one defect, one error.)
    if rule.check.is_some()
        || rule.value.is_some()
        || rule.path.is_some()
        || rule.resource.is_some()
        || rule.min_x.is_some()
        || rule.max_x.is_some()
        || rule.min_y.is_some()
        || rule.max_y.is_some()
        || rule.min_z.is_some()
        || rule.max_z.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': pairwise_separation does not use \
                 check/value/eventually_s/path/resource/bounds — it judges \
                 pair DISTANCE against min_distance and folds \
                 consecutive violating frames into episodes within \
                 window_s",
            rule.name
        )));
    }
}
