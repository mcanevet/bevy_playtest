use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // action_effect (judgement layer, the
    // agreement/relative-frame family's rung 3):
    // an injected scripted input opens an
    // obligation window at its injection frame;
    // entities matching `scoped_to` AT THAT FRAME
    // become obligated; within `window_s` each
    // obligated entity's observable must move in
    // the declared direction, optionally net of
    // ambient drift.

    // Required: the action, the scope, the
    // observable, and the window. Each has its
    // own doctrine below.
    let Some(action) = rule.action.as_ref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect requires 'action' \
             — {{\"kind\": \"key\"|\"mouse_button\", \"code\": ..., \
             \"frame\": ...}} naming the injected input that opens \
             the obligation window",
            rule.name
        )));
        return;
    };
    let Some(scoped_to) = rule.scoped_to.as_ref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect requires 'scoped_to' — \
             a with_component selector naming the obligated \
             population at the action frame",
            rule.name
        )));
        return;
    };
    let Some(observable) = rule.observable.as_ref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect requires 'observable' \
             — one of the three forms (leaf / vector / region), \
             each naming what the action must move and in which \
             direction",
            rule.name
        )));
        return;
    };
    let Some(window_s) = rule.window_s else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect requires 'window_s' — \
             the obligation's horizon in driver-leaf units \
             (default driver: the frame clock, so seconds); an \
             open-ended obligation is unjudgeable",
            rule.name
        )));
        return;
    };

    // Scope: with_component ONLY. `all` is a
    // guaranteed miss dressed as an obligation
    // (every Transform-bearing entity, scenery
    // included, would owe movement).
    match scoped_to {
        crate::enums::TargetSelector::WithComponent { name } => {
            if name.trim().is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': scoped_to with_component name \
                     must be non-empty",
                    rule.name
                )));
            }
        }
        crate::enums::TargetSelector::WithComponentAny { names } => {
            if names.is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': scoped_to with_component_any \
                     list must name at least one component",
                    rule.name
                )));
            }
            for name in names {
                if name.trim().is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': scoped_to with_component_any \
                         names must be non-empty",
                        rule.name
                    )));
                }
            }
        }
        crate::enums::TargetSelector::All => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': action_effect requires the \
                 with_component form for 'scoped_to' — 'all' \
                 obligates every Transform-bearing entity \
                 including static scenery, a guaranteed miss \
                 dressed as an obligation",
                rule.name
            )));
        }
    }

    // The action must name exactly one authored
    // injection: matched against the SAME bot
    // authoring lists the driver consumes. An
    // unmatched triple names an injection this
    // scenario never performs; a shared
    // kind+code+frame is ambiguous (occurrence
    // identity would be authoring order, an
    // unstable contract).
    //
    // Code matching is SPELLING-NORMALIZED on both
    // sides (MED-5): the driver normalizes key
    // names at injection ("space"/"Space"/
    // "Space"-aliases all inject KeyCode::Space),
    // so the action↔authoring match runs through
    // the SAME normalizers — an author who spells
    // the injection "Space" and the action "space"
    // names the same physical input. Un-
    // normalizable garbage falls back to the raw
    // comparison, so an unknown code still
    // rejects honestly (it matches nothing on
    // either side).
    let canon = |code: &str| -> String {
        match action.kind {
            ActionKind::Key => normalize_key_name(code)
                .map(str::to_string)
                .unwrap_or_else(|| code.to_string()),
            ActionKind::MouseButton => normalize_mouse_button_name(code)
                .map(str::to_string)
                .unwrap_or_else(|| code.to_string()),
        }
    };
    let action_code = canon(&action.code);
    let authored = match action.kind {
        ActionKind::Key => scenario
            .effective_bots()
            .flat_map(|bot| bot.key_presses.iter())
            .filter(|kp| kp.frame == action.frame && canon(&kp.key) == action_code)
            .count(),
        ActionKind::MouseButton => scenario
            .effective_bots()
            .flat_map(|bot| bot.mouse_clicks.iter())
            .filter(|mc| mc.frame == action.frame && canon(&mc.button) == action_code)
            .count(),
    };
    match authored {
        0 => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': the action ({} '{}' at frame {}) \
                 names an injection this scenario never performs — \
                 the action's kind/code/frame must match an authored \
                 key_presses/mouse_clicks entry",
                rule.name, action.kind, action.code, action.frame
            )));
        }
        1 => {}
        n => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': the action ({} '{}' at frame {}) \
                 matches {n} authored injections — the window \
                 opening is ambiguous; disambiguate by using \
                 distinct frames",
                rule.name, action.kind, action.code, action.frame
            )));
        }
    }

    // The window must elapse: the
    // stagnant_resource arithmetic verbatim —
    // an obligation the run can never observe
    // the end of is unjudgeable.
    if !window_s.is_finite() || window_s <= 0.0 {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': window_s must be a finite number > 0 \
             (got {window_s})",
            rule.name
        )));
    }
    let effective_wall_s = match rule.driver_units_per_second {
        Some(rate) => {
            if !rate.is_finite() || rate <= 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': driver_units_per_second must \
                     be a finite number > 0 (got {rate})",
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
        // Window fit counts from the ACTION FRAME,
        // not the run start: the obligation window
        // opens at `action.frame` (wall seconds:
        // frame / tps — the fixed-step contract),
        // so what must fit inside `duration_s` is
        // `action.frame / tps + effective_wall_s`
        // (the review's MED-1: a whole-run fit
        // check blessed a window that opens with
        // most of the run already spent).
        let action_wall_s = action.frame as f64 / scenario.tps.max(1) as f64;
        if action_wall_s + effective_wall_s > scenario.duration_s as f64 {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': window ({window_s} driver units, \
                 {effective_wall_s:.3}s effective) opening at the action \
                 frame ({}, {action_wall_s:.3}s in) exceeds the run \
                 duration ({duration}s) — the obligation window can \
                 never elapse before the run ends, so it is \
                 unjudgeable; shorten window_s, move the action \
                 earlier, or adjust driver_units_per_second",
                rule.name,
                action.frame,
                duration = scenario.duration_s
            )));
        }
    }
    // Driver fields: both-halves-or-neither, the
    // stagnant_resource doctrine verbatim; the
    // frame clock in seconds is the default driver.
    let has_dr = rule.driver_resource.is_some();
    let has_dp = rule.driver_path.is_some();
    if has_dr != has_dp {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect's driver needs both \
             'driver_resource' and 'driver_path' — omit both to \
             soak against the frame clock in seconds",
            rule.name
        )));
    }
    if rule.driver_units_per_second.is_some() && !(has_dr && has_dp) {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': driver_units_per_second needs the \
             driver declared ('driver_resource' + 'driver_path') — \
             the default frame-clock driver is seconds by \
             definition and has no declarable rate",
            rule.name
        )));
    }
    for field in [rule.driver_resource.as_deref(), rule.driver_path.as_deref()]
        .into_iter()
        .flatten()
    {
        if field.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': '{}' must be non-empty",
                rule.name, field
            )));
        }
    }

    // Observable-form validation.
    match observable {
        ActionObservable::Leaf { leaf, direction } => {
            if leaf.trim().is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': the leaf observable form \
                     requires a non-empty 'leaf' reflect path",
                    rule.name
                )));
            }
            // `direction` is enum-typed: an
            // unknown spelling already died at
            // parse. Pin the exhaustive match so
            // a future variant forces revisiting.
            let _ = direction;
        }
        ActionObservable::Vector {
            vector,
            min_advancement,
        } => {
            let mag_sq = vector.iter().map(|c| c * c).sum::<f32>();
            if !vector.iter().all(|c| c.is_finite()) || mag_sq <= 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': the vector observable must be \
                     finite and non-zero — a zero vector names no \
                     direction and judges nothing",
                    rule.name
                )));
            }
            if let Some(min_adv) = min_advancement {
                if !min_adv.is_finite() || *min_adv < 0.0 {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': 'min_advancement' must be \
                         a finite number >= 0 (got {min_adv}) — the \
                         advancement threshold is a magnitude",
                        rule.name
                    )));
                }
            }
        }
        ActionObservable::Region { region, .. } => {
            let center_ok = region.center.iter().all(|c| c.is_finite());
            let ext_ok = region
                .half_extents
                .iter()
                .all(|c| c.is_finite() && *c > 0.0);
            if !center_ok || !ext_ok {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': the region observable needs \
                     a finite center and positive finite \
                     half_extents — a distance trajectory to a \
                     malformed region is unjudgeable",
                    rule.name
                )));
            }
        }
    }

    // Ambient grammar: "subtract" REQUIRES a
    // reference population; a reference population
    // without subtraction is a parsed-but-never-read
    // knob.
    match (rule.ambient, rule.ambient_reference.as_ref()) {
        (None, None) => {}
        (Some(AmbientMode::Subtract), None) => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': ambient \"subtract\" requires \
                 'ambient_reference' — the mean delta of a \
                 non-acted reference population is the drift \
                 estimate being divided out",
                rule.name
            )));
        }
        (Some(AmbientMode::Subtract), Some(reference)) => match reference {
            crate::enums::TargetSelector::WithComponent { name } => {
                if name.trim().is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': ambient_reference \
                             with_component name must be non-empty",
                        rule.name
                    )));
                }
            }
            crate::enums::TargetSelector::WithComponentAny { names } => {
                if names.is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': ambient_reference \
                             with_component_any list must name \
                             at least one component",
                        rule.name
                    )));
                }
                for name in names {
                    if name.trim().is_empty() {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': ambient_reference \
                                 with_component_any names must \
                                 be non-empty",
                            rule.name
                        )));
                    }
                }
            }
            crate::enums::TargetSelector::All => {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': ambient_reference requires \
                         the with_component form — 'all' would \
                         include the obligated entities in their \
                         own drift estimate",
                    rule.name
                )));
            }
        },
        (None, Some(_)) => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': 'ambient_reference' is only read \
                 when 'ambient' is \"subtract\" — a reference \
                 population nobody subtracts is a foreign field",
                rule.name
            )));
        }
    }

    // Foreign fields: the reserved-field
    // doctrine. Everything outside the
    // action/scoped_to/observable/window/ambient/
    // driver grammar would be silently parsed
    // otherwise.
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
        || rule.min_distance.is_some()
        || rule.tolerance.is_some()
        || rule.grace_frames.is_some()
        || !rule.exclude_components.is_empty()
        || rule.region.is_some()
        || rule.eventually_s.is_some()
        || rule.after_s.is_some()
        || rule.before_s.is_some()
        || rule.target_selector.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect does not use \
             check/value/path/resource/bounds/min_distance/\
             tolerance/grace_frames/exclude_components/region/\
             eventually_s/after_s/before_s/target_selector — \
             the action grammar is action/scoped_to/observable/\
             window_s (+ optional ambient, ambient_reference, \
             and the shared driver triple)",
            rule.name
        )));
    }
    if rule.order_selector.is_some() || rule.warn_only.is_some() {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect does not use \
             order_selector/warn_only — the obligation scope is \
             'scoped_to' (bound at the action frame), and the \
             surface is deliberately minimal this slice (no \
             advisory companion)",
            rule.name
        )));
    }
    if rule.leader_selector.is_some()
        || rule.follower_selector.is_some()
        || rule.leader_path.is_some()
        || rule.follower_path.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect does not use \
             leader_selector/follower_selector/leader_path/\
             follower_path — the differential agreement grammar \
             is tracks' authoring surface; action_effect's \
             measurable is the 'observable' form",
            rule.name
        )));
    }
    if rule.arm_above.is_some()
        || rule.drop_amount.is_some()
        || rule.signal_path.is_some()
        || rule.restore_to.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect does not use \
             arm_above/drop/signal_path/restore_to — the L4 \
             temporal operator fields are resource-leaf \
             episode grammar; action_effect's obligation opens at \
             the action frame",
            rule.name
        )));
    }
    if rule.watch_path.is_some()
        || rule.leaf_where.is_some()
        || rule.driver.is_some()
        || rule.sampling_s.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect does not use \
             watch_path/leaf_where/driver/sampling_s — the \
             entity_stagnation grammar has no action-triggered \
             obligation form",
            rule.name
        )));
    }
    if rule.radius.is_some()
        || rule.cap.is_some()
        || rule.anchor_selector.is_some()
        || rule.anchor_half_extents.is_some()
        || rule.must_stay.is_some()
        || rule.allow_if.is_some()
        || rule.min_distance_from.is_some()
        || rule.spawn_only.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': action_effect does not use \
             radius/cap/anchor_selector/anchor_half_extents/\
             must_stay/allow_if/min_distance_from/spawn_only — \
             those belong to the spatial/crowd/containment \
             families; the action grammar is its own surface",
            rule.name
        )));
    }
}
