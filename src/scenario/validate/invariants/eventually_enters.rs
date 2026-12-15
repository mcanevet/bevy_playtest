use super::*;

pub(super) fn check(scenario: &Scenario, rule: &Invariant, errors: &mut Vec<ScenarioError>) {
    // At-least-once region membership (judgement
    // layer, spatial family): the pass-side
    // counterpart of forbidden_region — the SAME
    // RegionBox machinery judged for ENTRY instead
    // of absence. Selector: required with_component;
    // 'all' is rejected with the fly-over argument
    // (any static entity sitting inside the region
    // — walls, scenery, the region's own props —
    // would satisfy the obligation trivially and
    // the traversal reads proven when it never
    // happened; the false-confidence class this
    // rule exists to kill). Region: required and
    // validated finite, same arithmetic as
    // forbidden_region. Window: after_s/before_s
    // (frame-clock seconds — the existing field
    // vocabulary), DEFAULT 0..duration, effective
    // window printed in every finding. order_selector:
    // optional with_component converting the
    // no-order form (≥1 selected entity entering
    // suffices) into per-entity obligations.
    // warn_only: optional downgrade to the advisory
    // name. Everything else is foreign — including
    // window_s (an at-least-once obligation has no
    // dwell to soak: the grazing one-frame clip
    // counts EXACTLY as much as a committed stay;
    // that is the rule's point) and the driver
    // triple (the window is frame-clock seconds by
    // construction, not driver-leaf units).
    let name_names: Vec<String> = match rule.target_selector.as_ref() {
        Some(crate::enums::TargetSelector::WithComponent { name }) => {
            vec![name.clone()]
        }
        Some(crate::enums::TargetSelector::WithComponentAny { names }) => {
            if names.is_empty() {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': with_component_any list must name \
                     at least one component",
                    rule.name
                )));
            }
            names.clone()
        }
        _ => {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': eventually_enters requires \
             'target_selector: {{\"with_component\": {{\"name\": ...}}}}' \
             — the rule proves a named component's entities enter \
             the declared region, and 'all' would let any static \
             entity already inside (walls, scenery) satisfy the \
             obligation trivially — a fly-over reading green",
                rule.name
            )));
            return;
        }
    };
    for name in &name_names {
        if name.trim().is_empty() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': target_selector names must be non-empty",
                rule.name
            )));
        }
    }
    let Some(region) = rule.region.as_ref() else {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': eventually_enters requires 'region' — \
             an author-declared destination box, e.g. \
             {{\"center\": [0.0, 0.5, 0.0], \"half_extents\": [0.4, 1.0, 12.0]}}",
            rule.name
        )));
        return;
    };
    if region.center.iter().any(|c| !c.is_finite()) {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': region center must be finite in \
             every axis (got {:?})",
            rule.name, region.center
        )));
    }
    if region
        .half_extents
        .iter()
        .any(|h| !h.is_finite() || *h <= 0.0)
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': region half_extents must be finite \
             and > 0 in every axis (got {:?}) — a zero-thickness \
             destination is a plane, not a volume; use positive \
             extents",
            rule.name, region.half_extents
        )));
    }
    // order_selector: optional; with_component only.
    // 'all' is rejected twice over — an 'all' order
    // selector would obligate every Transform in the
    // world to enter the region (static scenery
    // included: a guaranteed miss dressed as an
    // obligation), and it reintroduces exactly the
    // trivial-satisfaction hole the target_selector
    // rejection closed.
    if let Some(order) = rule.order_selector.as_ref() {
        match order {
            crate::enums::TargetSelector::WithComponent { name: order_name } => {
                if order_name.trim().is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': order_selector's \
                         with_component name must be non-empty",
                        rule.name
                    )));
                }
            }
            crate::enums::TargetSelector::WithComponentAny { names } => {
                if names.is_empty() {
                    errors.push(ScenarioError::Rejected(format!(
                        "invariant '{}': order_selector's \
                         with_component_any list must name at \
                         least one component",
                        rule.name
                    )));
                }
                for order_name in names {
                    if order_name.trim().is_empty() {
                        errors.push(ScenarioError::Rejected(format!(
                            "invariant '{}': order_selector's \
                             with_component_any names must be \
                             non-empty",
                            rule.name
                        )));
                    }
                }
            }
            crate::enums::TargetSelector::All => {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': order_selector must be \
                     '{{\"with_component\": {{\"name\": ...}}}}' \
                     — 'all' would obligate every Transform in \
                     the world (walls, camera, scenery) to enter \
                     the region: a guaranteed miss dressed as an \
                     obligation",
                    rule.name
                )));
            }
        }
    }
    // Window: after_s/before_s, frame-clock seconds.
    // Defaults: 0 .. duration (the full run —
    // explicit in every finding, so the default is a
    // printed fact, never an assumption). Validation:
    // finite, non-negative, ordered, and FIT inside
    // the run — a window that opens after the run
    // ends can never be satisfied (unjudgeable), and
    // an end declared past duration silently
    // truncates at the run's end, which the author
    // would read as a satisfied window that was not
    // the one they declared.
    for (label, v) in [("after_s", rule.after_s), ("before_s", rule.before_s)] {
        if let Some(v) = v {
            if !v.is_finite() || v < 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "invariant '{}': {label} must be a finite \
                     number >= 0 (got {v}) — window bounds are \
                     frame-clock seconds",
                    rule.name
                )));
            }
        }
    }
    if let (Some(a), Some(b)) = (rule.after_s, rule.before_s) {
        if a >= b && a.is_finite() && b.is_finite() {
            errors.push(ScenarioError::Rejected(format!(
                "invariant '{}': after_s ({a}) must be < before_s \
                 ({b}) — an empty window can never be entered",
                rule.name
            )));
        }
    }
    if rule
        .after_s
        .is_some_and(|a| a.is_finite() && a >= scenario.duration_s)
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': after_s ({}) is not before the run \
             duration ({duration}s) — a window that opens at or \
             after the run ends can never be entered; shorten \
             after_s or lengthen the run",
            rule.name,
            rule.after_s.unwrap_or_default(),
            duration = scenario.duration_s
        )));
    }
    if rule
        .before_s
        .is_some_and(|b| b.is_finite() && b > scenario.duration_s)
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': before_s ({}) exceeds the run \
             duration ({duration}s) — the run ends first, so the \
             declared window silently truncates; declare the \
             window you can actually observe",
            rule.name,
            rule.before_s.unwrap_or_default(),
            duration = scenario.duration_s
        )));
    }
    // Foreign fields: the reserved-field doctrine.
    // window_s is the notable one — it is rejected
    // deliberately (see the arm header: no dwell to
    // soak). allow_if is forbidden_region's
    // exemption concept and is rejected by the
    // generic region/allow_if block; the driver
    // triple measures a soak that does not exist
    // here (the window is frame-clock seconds by
    // construction).
    if rule.check.is_some()
        || rule.value.is_some()
        || rule.path.is_some()
        || rule.resource.is_some()
        || rule.window_s.is_some()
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
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': eventually_enters does not use \
             check/value/path/resource/window_s/bounds/\
             min_distance/tolerance/grace_frames/\
             exclude_components — it proves at-least-once entry \
             into the declared region within the after_s/before_s \
             window (frame-clock seconds); there is no dwell to \
             soak, so window_s and the driver fields do not apply",
            rule.name
        )));
    }
    if rule.driver_resource.is_some()
        || rule.driver_path.is_some()
        || rule.driver_units_per_second.is_some()
    {
        errors.push(ScenarioError::Rejected(format!(
            "invariant '{}': eventually_enters does not use \
             driver_resource/driver_path/\
             driver_units_per_second — the after_s/before_s \
             window is frame-clock seconds by construction, not \
             driver-leaf units; there is no soak to schedule",
            rule.name
        )));
    }
}
