use super::*;

/// The per-bot honesty guards and the per-bot-type requirements, run
/// over the effective bot set (the singular `bot` or the `bots` list).
pub(super) fn check_bots(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    // Passive runs promise no inputs — the OBSERVE-ONLY contract.
    // Both honesty guards are HOISTED out of the per-bot-type
    // blocks below: the promise is bot-independent, and the
    // per-bot split left silent holes in the matrix (a passive
    // chaos scenario declaring scripted mouse inputs loaded
    // fine — and the unconditional scripted mouse system fired
    // those clicks while the report claimed observation-only).
    // Whether the declared inputs would FIRE (scheduled
    // unconditionally) or be DISCARDED (per-bot scheduling) is
    // an implementation detail; declaring them at all contradicts
    // the flag, so the loader must reject either way. Either
    // side can give: remove the inputs or drop "passive".
    //
    // Multi-bot (memo §3.2): the same honesty guards run PER
    // EFFECTIVE BOT — a passive entry is a legal SPECTATOR while
    // its siblings play; a passive bot declaring inputs is an
    // authoring contradiction whoever makes it. Rule 9: explore
    // and seed on a bots entry are parsed-and-inert in v1
    // (keyboard-only multi-bot never draws chaos choices),
    // documented in the schema page, NOT rejected (silent-parse
    // hazard rejected elsewhere refers to knobs no behavior
    // reads; these two have defined semantics: none).
    let effective_bots: Vec<&BotConfig> = if scenario.bots.is_empty() {
        scenario.bot.as_ref().into_iter().collect()
    } else {
        scenario.bots.iter().collect()
    };
    let multi = scenario.is_multi_bot();
    for (idx, bot) in effective_bots.iter().enumerate() {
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
            if bot.passive && (!surface.keys.is_empty() || !surface.mouse_buttons.is_empty()) {
                errors.push(ScenarioError::Rejected(
                    "passive bot declares an input surface (raw_surface with \
                     keys or mouse_buttons) — passive runs emit no inputs; \
                     remove the surface or drop \"passive\""
                        .into(),
                ));
            }
        }
        // Bot-specific requirements.
        if bot.bot_type == BotType::SyntheticKeyboard {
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
                    "synthetic_keyboard bot requires a non-empty key_presses, \
                     mouse_clicks, mouse_motion, mouse_scrolls or gamepad list \
                     (or \"passive\": true for an intentional observe-only run)"
                        .into(),
                ));
            }
            for kp in &bot.key_presses {
                if normalize_key_name(&kp.key).is_none() {
                    // Fleet entries NAME THEIR INDEX (T-multi-5): a
                    // bots-list error must point at the offending
                    // entry, not just the key. The singular bot keeps
                    // today's message byte-identically (rule 1).
                    let err = unknown_key_error(&kp.key, Some(kp.frame));
                    if multi {
                        errors.push(ScenarioError::Rejected(format!("bots entry {idx}: {err}")));
                    } else {
                        errors.push(ScenarioError::Rejected(err));
                    }
                }
            }
        }
    }
}
