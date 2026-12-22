use super::*;

/// The per-bot honesty guards and the per-bot-type requirements.
pub(super) fn check_bots(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    // Passive runs promise no inputs — the OBSERVE-ONLY contract.
    // Both honesty guards are HOISTED out of the per-bot-type
    // blocks below: the promise is bot-independent, and the
    // per-bot split left silent holes in the matrix (a passive
    // explorer scenario declaring scripted mouse inputs loaded
    // fine — and the unconditional scripted mouse system fired
    // those clicks while the report claimed observation-only).
    // Whether the declared inputs would FIRE (scheduled
    // unconditionally) or be DISCARDED (per-bot scheduling) is
    // an implementation detail; declaring them at all contradicts
    // the flag, so the loader must reject either way. Either
    // side can give: remove the inputs or drop "passive".
    let Some(bot) = scenario.bot.as_ref() else {
        return;
    };
    if bot.passive
        && (!bot.key_presses.is_empty()
            || !bot.mouse_clicks.is_empty()
            || !bot.mouse_motion.is_empty()
            || !bot.mouse_scrolls.is_empty()
            || !bot.gamepad_connects.is_empty()
            || !bot.gamepad_buttons.is_empty()
            || !bot.gamepad_axes.is_empty())
    {
        errors.push(ScenarioError::Rejected(
            "passive bot declares scripted inputs (key_presses, \
             mouse_clicks, mouse_motion, mouse_scrolls or gamepad \
             inputs) — passive runs emit no inputs; remove the inputs \
             or drop \"passive\""
                .into(),
        ));
    }
    if let Some(surface) = &bot.raw_surface {
        if bot.passive
            && (surface.keys.as_ref().is_some_and(|k| !k.is_empty())
                || !surface.mouse_buttons.is_empty()
                || surface.pads.as_ref().is_some_and(|p| !p.is_empty()))
        {
            errors.push(ScenarioError::Rejected(
                "passive bot declares an input surface (raw_surface with \
                 keys, mouse_buttons or pads) — passive runs emit no \
                 inputs; remove the surface or drop \"passive\""
                    .into(),
            ));
        }
    }
    // The old chaos exploration switch was removed: reject it loudly
    // and point at the explorer bot instead of silently ignoring it.
    if let Some(explore) = bot.explore {
        let msg = if explore {
            "bot.explore was removed — use \"type\": \"explorer\" for the \
             exploring bot"
        } else {
            "bot.explore was removed — the chaos bot is always uniformly \
             random; remove the field (use \"type\": \"explorer\" for the \
             exploring bot)"
        };
        errors.push(ScenarioError::Rejected(msg.to_string()));
    }
    // Bot-specific requirements.
    if bot.bot_type == BotType::Scripted {
        // `key_presses` OR `mouse_clicks` must be non-empty: a
        // mouse-only scripted scenario is valid (the docs advertise
        // `mouse_clicks` as orthogonal to the bot's keyboard half).
        // `passive: true` opts OUT: an intentional observe-only run
        // (empty lists, no inputs emitted) — the accidental-typo
        // guard applies only without the explicit opt-in.
        if !bot.passive
            && bot.key_presses.is_empty()
            && bot.mouse_clicks.is_empty()
            && bot.mouse_motion.is_empty()
            && bot.mouse_scrolls.is_empty()
            && bot.gamepad_connects.is_empty()
            && bot.gamepad_buttons.is_empty()
            && bot.gamepad_axes.is_empty()
        {
            errors.push(ScenarioError::Rejected(
                "scripted bot requires a non-empty key_presses, mouse_clicks, \
                 mouse_motion, mouse_scrolls or gamepad list (or \
                 \"passive\": true for an intentional observe-only run)"
                    .into(),
            ));
        }
        for kp in &bot.key_presses {
            if normalize_key_name(&kp.key).is_none() {
                errors.push(ScenarioError::Rejected(unknown_key_error(
                    &kp.key,
                    Some(kp.frame),
                )));
            }
        }
    }
}

/// The bot-set grammar: a scenario must declare a bot.
pub(super) fn check_bot_set_grammar(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    if scenario.bot.is_none() {
        errors.push(ScenarioError::Rejected(
            "scenario must declare a bot — 'bot' carries the player".into(),
        ));
    }
}
