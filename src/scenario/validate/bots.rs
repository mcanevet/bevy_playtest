use super::*;

/// The per-bot honesty guards and the per-bot-type requirements, run
/// over the effective bot set (the singular `bot` or the `bots` list).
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
    //
    // Multi-bot (memo §3.2): the same honesty guards run PER
    // EFFECTIVE BOT — a passive entry is a legal SPECTATOR while
    // its siblings play; a passive bot declaring inputs is an
    // authoring contradiction whoever makes it. Rule 9: seed on a
    // bots entry is parsed-and-inert in v1 (a keyboard-only multi-bot
    // runs fixed authored timelines), documented in the schema page, NOT
    // rejected (silent-parse hazard rejected elsewhere refers to knobs
    // no behavior reads; seed has defined semantics: none).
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
        // Policy is an explorer-only knob: a non-default policy on any
        // other bot would be silently ignored, so reject it loudly per
        // the schema's "no silent no-op" convention.
        if bot.bot_type != BotType::Explorer && bot.policy != crate::scenario::BotPolicy::Scheduler
        {
            let msg = format!(
                "bot.policy = \"{}\" is only supported on explorer bots \
                 (this bot is {}); remove policy or use \"type\": \"explorer\"",
                bot.policy, bot.bot_type
            );
            if multi {
                errors.push(ScenarioError::Rejected(format!("bots entry {idx}: {msg}")));
            } else {
                errors.push(ScenarioError::Rejected(msg));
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
            if multi {
                errors.push(ScenarioError::Rejected(format!("bots entry {idx}: {msg}")));
            } else {
                errors.push(ScenarioError::Rejected(msg.to_string()));
            }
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

/// The bot-set grammar: `bot` XOR `bots`, at least one bot, and the v1
/// multi-bot restrictions (scripted entries, no mouse/gamepad).
/// Runs before the per-bot lints so those see the validated set.
pub(super) fn check_bot_set_grammar(scenario: &Scenario, errors: &mut Vec<ScenarioError>) {
    // Bot-set grammar (the multi-bot surface, memo §3.1 rules
    // 1-7). Hoisted BEFORE every per-bot lint: the structural
    // rules are bot-count-independent, and the per-bot loop
    // below must run on the VALIDATED effective set (a both-present
    // scenario would otherwise lint the singular bot while the
    // multi-bot half rode along silently).
    // Rule 2: `bot` XOR `bots`, never both. (Rule 1 — `bot` alone
    // — is the existing battery, byte-identical.)
    if scenario.bot.is_some() && !scenario.bots.is_empty() {
        errors.push(ScenarioError::Rejected(
            "scenario declares both 'bot' and a non-empty 'bots' — \
             they are mutually exclusive; move the bots into 'bots' \
             and drop 'bot' (the singular field is deprecated)"
                .into(),
        ));
    }
    // Rules 4+5: neither present (an EMPTY `bots` counts as
    // absent — OQ-2, generator-friendliness). The typo case (a
    // `bots:` array with nothing in it and no `bot`) lands here
    // with a message naming both fields.
    if scenario.bot.is_none() && scenario.bots.is_empty() {
        errors.push(ScenarioError::Rejected(
            "scenario must declare a bot or a non-empty bots list — \
             neither 'bot' nor 'bots' carries a player"
                .into(),
        ));
    }
    // Rules 6+7: v1 multi-bot restrictions, per-entry and LOUD.
    // A non-scripted entry or a mouse-armed entry would
    // otherwise be a silent single-owner artifact — the scripted
    // mouse systems read ONE owner's list today. Names the entry
    // INDEX so fleet logs and lint mode point at the offender.
    if !scenario.bots.is_empty() {
        for (i, bot) in scenario.bots.iter().enumerate() {
            if bot.bot_type != BotType::Scripted {
                errors.push(ScenarioError::Rejected(format!(
                    "bots entry {i} is a {} bot — multi-bot scenarios \
                     accept scripted entries only in v1 \
                     (one scripted keyboard per player)",
                    bot.bot_type
                )));
            }
            if !bot.mouse_clicks.is_empty()
                || !bot.mouse_motion.is_empty()
                || !bot.mouse_scrolls.is_empty()
                || !bot.gamepad_connects.is_empty()
                || !bot.gamepad_buttons.is_empty()
                || !bot.gamepad_axes.is_empty()
            {
                errors.push(ScenarioError::Rejected(format!(
                    "bots entry {i} declares mouse_clicks, mouse_motion, \
                     mouse_scrolls or gamepad inputs — multi-bot scenarios \
                     drive keyboards only in v1 (remove the mouse/gamepad \
                     inputs or move them to a single-bot scenario)",
                )));
            }
        }
    }
}
