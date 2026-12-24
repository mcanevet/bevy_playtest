use super::*;

/// "Did you mean" suggestions for typos. Levenshtein distance capped at 2.
pub fn suggest_similar(input: &str, candidates: &[String]) -> Option<String> {
    let lower = input.to_ascii_lowercase();
    let mut best: Option<(usize, &String)> = None;
    for cand in candidates {
        let d = levenshtein(&lower, &cand.to_ascii_lowercase());
        if d <= 2 && best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, cand));
        }
    }
    best.map(|(_, c)| c.clone())
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j + 1] + 1)
                .min(cur[j] + 1)
                .min(prev[j] + if ca == cb { 0 } else { 1 });
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn key_format_help() -> String {
    "accepted key formats: 'Space'/'space', 'Enter'/'enter', 'Escape', 'Tab', 'Backspace', \
     'ArrowUp'/'up', 'ArrowDown'/'down', 'ArrowLeft'/'left', 'ArrowRight'/'right', 'Shift', \
     'Ctrl', 'Alt', single letters ('w') or 'KeyW' style, digits 0-9"
        .to_string()
}

/// Normalize a mouse-button name to its canonical spelling
/// (e.g. "left" -> "Left"). Returns `None` for unknown names.
pub fn normalize_mouse_button_name(name: &str) -> Option<&'static str> {
    let canonical = match name.to_ascii_lowercase().as_str() {
        "left" => "Left",
        "right" => "Right",
        "middle" => "Middle",
        "back" => "Back",
        "forward" => "Forward",
        _ => return None,
    };
    Some(canonical)
}

/// Normalize a mouse-scroll unit name ("line"/"pixel", case-insensitive)
/// to the `MouseScrollUnit` the driver writes. Returns `None` for
/// unknown names — a typo must reject loudly, not silently default to
/// lines (the unknown-button-name doctrine).
pub fn scroll_unit_from_authored(name: &str) -> Option<bevy_input::mouse::MouseScrollUnit> {
    match name.to_ascii_lowercase().as_str() {
        "line" => Some(bevy_input::mouse::MouseScrollUnit::Line),
        "pixel" => Some(bevy_input::mouse::MouseScrollUnit::Pixel),
        _ => None,
    }
}

/// Known mouse-button names, for did-you-mean suggestions.
pub const KNOWN_MOUSE_BUTTONS: &[&str] = &["left", "right", "middle", "back", "forward"];

/// Standard gamepad button names (snake_case aliases of bevy 0.20.1's
/// `GamepadButton` variants, `gamepad.rs` enum list — 19 standard
/// variants; `Other(u32)` has no stable name across backends and is
/// deliberately unscriptable). Used for normalization and
/// did-you-mean suggestions.
pub const KNOWN_GAMEPAD_BUTTONS: &[&str] = &[
    "south",
    "east",
    "north",
    "west",
    "c",
    "z",
    "left_trigger",
    "left_trigger2",
    "right_trigger",
    "right_trigger2",
    "select",
    "start",
    "mode",
    "left_thumb",
    "right_thumb",
    "dpad_up",
    "dpad_down",
    "dpad_left",
    "dpad_right",
];

/// Standard gamepad axis names (snake_case aliases of bevy 0.20.1's
/// `GamepadAxis` variants, `gamepad.rs` enum list — 6 standard axes;
/// `Other(u32)` is excluded like the button counterpart).
pub const KNOWN_GAMEPAD_AXES: &[&str] = &[
    "left_stick_x",
    "left_stick_y",
    "left_z",
    "right_stick_x",
    "right_stick_y",
    "right_z",
];

/// Normalize a gamepad-button name to its canonical snake_case
/// spelling. Case-insensitive on input ("South", "SOUTH" accepted)
/// — the alias list is already lowercase.
pub fn normalize_gamepad_button_name(name: &str) -> Option<&'static str> {
    KNOWN_GAMEPAD_BUTTONS
        .iter()
        .find(|b| b.eq_ignore_ascii_case(name))
        .copied()
}

/// See [`normalize_gamepad_button_name`].
pub fn normalize_gamepad_axis_name(name: &str) -> Option<&'static str> {
    KNOWN_GAMEPAD_AXES
        .iter()
        .find(|a| a.eq_ignore_ascii_case(name))
        .copied()
}

/// Unknown-gamepad-button error with a did-you-mean suggestion.
pub fn unknown_gamepad_button_error(button: &str, at: Option<u64>) -> String {
    let mut msg = format!(
        "unknown gamepad button '{}'{}",
        button,
        at.map(|f| format!(" at frame {f}")).unwrap_or_default()
    );
    let cands: Vec<String> = KNOWN_GAMEPAD_BUTTONS
        .iter()
        .map(|s| s.to_string())
        .collect();
    if let Some(sug) = suggest_similar(button, &cands) {
        msg.push_str(&format!(
            " — did you mean '{sug}'? Known buttons: south, east, north, west, c, z, \
             left_trigger, left_trigger2, right_trigger, right_trigger2, select, start, \
             mode, left_thumb, right_thumb, dpad_up, dpad_down, dpad_left, dpad_right"
        ));
    } else {
        msg.push_str(
            " — known buttons: south, east, north, west, c, z, left_trigger, left_trigger2, \
             right_trigger, right_trigger2, select, start, mode, left_thumb, right_thumb, \
             dpad_up, dpad_down, dpad_left, dpad_right",
        );
    }
    msg
}

/// Unknown-gamepad-axis error with a did-you-mean suggestion.
pub fn unknown_gamepad_axis_error(axis: &str, at: Option<u64>) -> String {
    let mut msg = format!(
        "unknown gamepad axis '{}'{}",
        axis,
        at.map(|f| format!(" at frame {f}")).unwrap_or_default()
    );
    let cands: Vec<String> = KNOWN_GAMEPAD_AXES.iter().map(|s| s.to_string()).collect();
    if let Some(sug) = suggest_similar(axis, &cands) {
        msg.push_str(&format!(
            " — did you mean '{sug}'? Known axes: left_stick_x, left_stick_y, left_z, \
             right_stick_x, right_stick_y, right_z"
        ));
    } else {
        msg.push_str(
            " — known axes: left_stick_x, left_stick_y, left_z, right_stick_x, \
             right_stick_y, right_z",
        );
    }
    msg
}

/// Unknown-mouse-button error with a did-you-mean suggestion.
pub fn unknown_mouse_button_error(button: &str, at: Option<u64>) -> String {
    let mut msg = format!(
        "unknown mouse button '{}'{}",
        button,
        at.map(|f| format!(" at frame {f}")).unwrap_or_default()
    );
    let cands: Vec<String> = KNOWN_MOUSE_BUTTONS.iter().map(|s| s.to_string()).collect();
    if let Some(sug) = suggest_similar(button, &cands) {
        msg.push_str(&format!(" — did you mean '{sug}'?"));
    }
    msg.push_str(" (valid: left, right, middle, back, forward)");
    msg
}

/// Unknown-key error with a did-you-mean suggestion.
pub fn unknown_key_error(key: &str, at: Option<u64>) -> String {
    let mut msg = format!(
        "unknown key name '{}'{}",
        key,
        at.map(|f| format!(" at frame {f}")).unwrap_or_default()
    );
    let cands: Vec<String> = KNOWN_KEY_NAMES.iter().map(|s| s.to_string()).collect();
    if let Some(sug) = suggest_similar(key, &cands) {
        msg.push_str(&format!(" — did you mean '{sug}'?"));
    }
    msg.push_str(&format!(" ({})", key_format_help()));
    msg
}

/// Bot inputs: the scripted mouse, scroll, gamepad and explorer-surface
/// lists — every entry is checked for a real name and a frame it can
/// actually fire on.
pub(super) fn check_inputs(scenario: &Scenario, total_ticks: u64, errors: &mut Vec<ScenarioError>) {
    // The single-owner fields below (scripted mouse clicks/motion
    // validation, explorer surface validation) run on the SINGULAR
    // bot only: rule 7 already rejected any bots entry carrying
    // mouse inputs, and rule 6 rejected non-keyboard entries, so
    // a validated multi-bot scenario has nothing for these loops
    // to find. The singular bot keeps every existing lint
    // byte-identically (rule 1).
    //
    // NO early return here: the run-level checks AFTER this block
    // (invariant-name/duplicate validation and friends) apply to
    // multi-bot scenarios exactly as to single-bot ones — a
    // `bots:`-authored scenario with a duplicate invariant name
    // must reject identically.
    if let Some(single_bot) = scenario.bot.as_ref() {
        // Scripted mouse clicks: every button must be a real button the
        // harness can inject (an unknown name would silently no-op).
        for click in &single_bot.mouse_clicks {
            if normalize_mouse_button_name(&click.button).is_none() {
                errors.push(ScenarioError::Rejected(unknown_mouse_button_error(
                    &click.button,
                    Some(click.frame),
                )));
            }
            check_scheduled_input_frame("mouse_clicks", "", click.frame, total_ticks, errors);
            check_hold_release_arithmetic(
                "mouse_clicks",
                "",
                click.frame,
                click.hold_frames,
                errors,
            );
            if click.hold_frames == 0 {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_clicks at frame {}: hold_frames must be >= 1 (a \
                     zero-frame hold is a same-frame press+release, which \
                     ButtonInput cancels)",
                    click.frame
                )));
            }
            // Cursor teleport: position coordinates come as a PAIR
            // — both present (legacy teleport form) or both absent
            // (click-in-place). A half-specified position is an authoring
            // slip that must reject loudly, not default one axis to 0.
            match (&click.x, &click.y) {
                (Some(_), None) | (None, Some(_)) => {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_clicks at frame {}: specify BOTH x and y \
                         (teleport form) or NEITHER (click-in-place) — a \
                         half-specified position is ambiguous",
                        click.frame
                    )));
                }
                _ => {}
            }
        }
        // Scripted mouse motion: a zero-repeat entry writes nothing (a
        // silent no-op the author probably meant as "repeat forever"),
        // and NaN/infinite deltas would poison cursor arithmetic
        // silently.
        let mut steering_seen = false;
        let mut raw_seen = false;
        for motion in &single_bot.mouse_motion {
            if motion.repeat_frames == 0 {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_motion at frame {}: repeat_frames must be >= 1 (a \
                     zero-repeat motion writes nothing — a silent no-op)",
                    motion.frame
                )));
            }
            // Exactly one of the three programs: raw (dx+dy), turn_to,
            // aim_at_point. More than one is an authoring collision;
            // NONE at all (no fields) is an empty entry (nothing to
            // write). Half-raw (one of dx/dy) mirrors the clicks'
            // pair-form doctrine: a half-specified delta is ambiguous.
            let programs = [
                motion.dx.is_some() && motion.dy.is_some(),
                motion.turn_to.is_some(),
                motion.aim_at_point.is_some(),
            ]
            .iter()
            .filter(|&&p| p)
            .count();
            if motion.dx.is_some() != motion.dy.is_some() {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_motion at frame {}: specify BOTH dx and dy (raw \
                     form) or NEITHER (steering form) — a half-specified \
                     delta is ambiguous",
                    motion.frame
                )));
            } else if programs == 0 && motion.dx.is_none() {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_motion at frame {}: entry carries no program \
                     (declare dx+dy, turn_to, or aim_at_point) — it would \
                     write nothing (a silent no-op)",
                    motion.frame
                )));
            } else if programs > 1 {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_motion at frame {}: entries are mutually \
                     exclusive — declare exactly ONE of dx/dy, turn_to, \
                     aim_at_point (got {} programs)",
                    motion.frame, programs
                )));
            }
            if motion.turn_to.is_some() || motion.aim_at_point.is_some() {
                steering_seen = true;
            }
            if motion.dx.is_some() {
                raw_seen = true;
            }
            if let (Some(dx), Some(dy)) = (motion.dx, motion.dy) {
                if !dx.is_finite() || !dy.is_finite() {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_motion at frame {}: dx/dy must be finite \
                         (got ({}, {})) — NaN/infinite deltas poison \
                         cursor arithmetic",
                        motion.frame, dx, dy
                    )));
                }
            }
            // Steering-form field sanity: the sweep math divides by
            // radians_per_pixel and by repeat_frames, and atan2 needs
            // a defined heading (from != to).
            let (rpp, yaw, from, to) = match (&motion.turn_to, &motion.aim_at_point) {
                (Some(turn), _) => (
                    Some(turn.radians_per_pixel),
                    Some(turn.yaw_radians),
                    None,
                    None,
                ),
                (None, Some(aim)) => (
                    Some(aim.radians_per_pixel),
                    None,
                    Some(aim.from),
                    Some(aim.to),
                ),
                (None, None) => (None, None, None, None),
            };
            if let Some(rpp) = rpp {
                if !rpp.is_finite() || rpp == 0.0 {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_motion at frame {}: radians_per_pixel must \
                         be finite and nonzero (got {}) — the sweep divides \
                         by it; zero/NaN silently writes garbage",
                        motion.frame, rpp
                    )));
                }
            }
            if let (Some([fx, fz]), Some([tx, tz])) = (from, to) {
                if !fx.is_finite() || !fz.is_finite() || !tx.is_finite() || !tz.is_finite() {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_motion at frame {}: aim_at_point from/to \
                         must be finite — NaN/infinite geometry poisons \
                         the heading computation",
                        motion.frame
                    )));
                } else if fx == tx && fz == tz {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_motion at frame {}: aim_at_point to == from \
                         — a coincident aim has no defined heading",
                        motion.frame
                    )));
                }
            }
            if let Some(yaw) = yaw {
                if !yaw.is_finite() {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_motion at frame {}: turn_to yaw_radians must \
                         be finite (got {}) — NaN target poisons the sweep",
                        motion.frame, yaw
                    )));
                }
            }
            if let Some(aim) = &motion.aim_at_point {
                if !aim.yaw_zero_radians.is_finite() {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_motion at frame {}: aim_at_point \
                         yaw_zero_radians must be finite (got {}) — NaN \
                         heading poisons the target computation",
                        motion.frame, aim.yaw_zero_radians
                    )));
                }
            }
            // An entry starting at/past the run end writes nothing across
            // the whole run — the same silent no-op zero-repeat guards
            // against, and the driver's window bound would otherwise add
            // two author-controlled u64s unchecked.
            if motion.frame >= total_ticks {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_motion at frame {}: entry starts at/past the run \
                     end ({} ticks) — it would apply on no frame (a silent \
                     no-op)",
                    motion.frame, total_ticks
                )));
            }
        }
        // Mix rule: raw entries have NO declared yaw scale, so their yaw
        // contribution is unknowable at compile time; mixing them with
        // steering entries would force the compiler to guess a scale
        // (a silent-wrong-turn hazard — the exact class the steering
        // forms exist to remove). Reject the mix; convert by hand if
        // truly needed (or add a turn_to for the raw segment).
        if steering_seen && raw_seen {
            errors.push(ScenarioError::Rejected(
                "mouse_motion: raw dx/dy entries and steering entries \
                 (turn_to/aim_at_point) cannot mix — a raw entry's yaw \
                 contribution is unknowable at compile time, so the \
                 accumulated-yaw accounting would have to guess (a \
                 silent-wrong-turn hazard). Express the raw segment as a \
                 turn_to, or drop the steering entries"
                    .into(),
            ));
        }
        // Scripted scroll wheel: a zero-delta entry writes a message
        // nothing reacts to (the same silent-no-op doctrine as
        // `repeat_frames: 0`); NaN/infinite deltas poison zoom
        // arithmetic silently; an unknown unit name would be
        // indistinguishable from an author meaning "line" and getting
        // a default — rejected loudly instead, mirroring the unknown
        // button-name doctrine.
        for scroll in &single_bot.mouse_scrolls {
            match (&scroll.x, &scroll.y) {
                (Some(_), None) | (None, Some(_)) => {
                    errors.push(ScenarioError::Rejected(format!(
                        "mouse_scrolls at frame {}: specify BOTH x and y \
                         (positioned scroll) or NEITHER — a half-specified \
                         position is ambiguous",
                        scroll.frame
                    )));
                }
                (Some(x), Some(y)) => {
                    if !x.is_finite() || !y.is_finite() {
                        errors.push(ScenarioError::Rejected(format!(
                            "mouse_scrolls at frame {}: x/y must be finite \
                             (got ({x}, {y})) — NaN/infinite positions poison \
                             cursor state",
                            scroll.frame
                        )));
                    }
                }
                (None, None) => {}
            }
            if scroll.dx == 0.0 && scroll.dy == 0.0 {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_scrolls at frame {}: dx and dy are both zero — a \
                     zero-delta scroll writes a message nothing reacts to \
                     (a silent no-op)",
                    scroll.frame
                )));
            }
            if !scroll.dx.is_finite() || !scroll.dy.is_finite() {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_scrolls at frame {}: dx/dy must be finite \
                     (got ({}, {})) — NaN/infinite deltas poison zoom \
                     arithmetic",
                    scroll.frame, scroll.dx, scroll.dy
                )));
            }
            if scroll_unit_from_authored(&scroll.unit).is_none() {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_scrolls at frame {}: unknown unit '{}' — use \
                     \"line\" (mouse-wheel notches) or \"pixel\" \
                     (trackpad smooth scroll)",
                    scroll.frame, scroll.unit
                )));
            }
            if scroll.frame >= total_ticks {
                errors.push(ScenarioError::Rejected(format!(
                    "mouse_scrolls at frame {}: entry starts at/past the run \
                     end ({} ticks) — it would fire on no frame (a silent \
                     no-op)",
                    scroll.frame, total_ticks
                )));
            }
        }
        // Scripted gamepad: three lists with shared frame doctrine.
        // The connect list is REQUIRED if either input list is
        // non-empty (writing events for an unconnected pad is a
        // silent hole bevy itself tolerates — the processing
        // system skips entities missing the Gamepad component —
        // so the LOADER must demand the connect and enforce the
        // ordering: the pad is materialized by PreUpdate of
        // connect_frame+1, so an input at connect_frame or earlier
        // races the insert; reject unless input.frame >
        // connect.frame (strictly). Monotonicity is NOT enforced
        // within lists (multiple entries may share a frame, real
        // backends batch), but the RUN-END bound mirrors the mouse
        // lists. NaN/non-finite axis values poison the analog
        // state silently (the same doctrine as motion/scroll
        // deltas). Button and axis names resolve against bevy's
        // standard enums via the normalization layer, with
        // did-you-mean suggestions on unknowns.
        // The NaN arm below has NO negative twin BY DESIGN, the
        // scroll precedent: scenario JSON cannot carry NaN/inf
        // (serde_json rejects them at the number layer before
        // validation runs), so the arm is defended by construction
        // — defense-in-depth for programmatic Rust API authors only.
        // No connect list is only legal when no inputs exist — the
        // emptiness guard below rejects the combination; None here
        // simply disables the ordering check.
        let first_connect_frame = single_bot.gamepad_connects.first().map(|c| c.frame);
        for connect in &single_bot.gamepad_connects {
            if connect.frame >= total_ticks {
                errors.push(ScenarioError::Rejected(format!(
                    "gamepad_connects at frame {}: entry starts at/past the run \
                     end ({} ticks) — it would fire on no frame (a silent \
                     no-op)",
                    connect.frame, total_ticks
                )));
            }
        }
        if !single_bot.gamepad_buttons.is_empty() || !single_bot.gamepad_axes.is_empty() {
            if first_connect_frame.is_none() {
                errors.push(ScenarioError::Rejected(
                    "gamepad_buttons/gamepad_axes declared without a \
                     gamepad_connects entry — events for an unconnected pad \
                     are silently dropped by the engine; connect a pad first"
                        .into(),
                ));
                // Names/frames below still validated; without a connect
                // frame the ordering check cannot run.
            }
            for button in &single_bot.gamepad_buttons {
                if normalize_gamepad_button_name(&button.button).is_none() {
                    errors.push(ScenarioError::Rejected(format!(
                        "gamepad_buttons at frame {}: {}",
                        button.frame,
                        unknown_gamepad_button_error(&button.button, None)
                    )));
                }
                check_scheduled_input_frame(
                    "gamepad_buttons",
                    "",
                    button.frame,
                    total_ticks,
                    errors,
                );
                check_hold_release_arithmetic(
                    "gamepad_buttons",
                    "",
                    button.frame,
                    button.hold_frames,
                    errors,
                );
                if let Some(cf) = first_connect_frame {
                    if button.frame <= cf {
                        errors.push(ScenarioError::Rejected(format!(
                            "gamepad_buttons at frame {}: references the pad \
                             BEFORE it exists — connect at frame {} is \
                             processed by the engine in PreUpdate of frame {}, \
                             so button frames must be > {}",
                            button.frame,
                            cf,
                            cf + 1,
                            cf
                        )));
                    }
                }
            }
            for axis in &single_bot.gamepad_axes {
                if normalize_gamepad_axis_name(&axis.axis).is_none() {
                    errors.push(ScenarioError::Rejected(format!(
                        "gamepad_axes at frame {}: {}",
                        axis.frame,
                        unknown_gamepad_axis_error(&axis.axis, None)
                    )));
                }
                if !axis.value.is_finite() {
                    errors.push(ScenarioError::Rejected(format!(
                        "gamepad_axes at frame {}: value must be finite (got {}) \
                         — NaN/infinite values poison the analog state",
                        axis.frame, axis.value
                    )));
                }
                if axis.frame >= total_ticks {
                    errors.push(ScenarioError::Rejected(format!(
                        "gamepad_axes at frame {}: entry starts at/past the \
                         run end ({} ticks) — it would fire on no frame (a \
                         silent no-op)",
                        axis.frame, total_ticks
                    )));
                }
                if let Some(cf) = first_connect_frame {
                    if axis.frame <= cf {
                        errors.push(ScenarioError::Rejected(format!(
                            "gamepad_axes at frame {}: references the pad \
                             BEFORE it exists — connect at frame {} is \
                             processed by the engine in PreUpdate of frame {}, \
                             so axis frames must be > {}",
                            axis.frame,
                            cf,
                            cf + 1,
                            cf
                        )));
                    }
                }
            }
        }
        // Explorer input surface: every declared key/button/pad must
        // be a real recognized name the bot can actually use; a fully
        // empty surface yields a bot that can do nothing.
        if single_bot.bot_type == BotType::Explorer {
            if let Some(surface) = &single_bot.raw_surface {
                if let Some(keys) = &surface.keys {
                    for key in keys {
                        if normalize_key_name(key).is_none() {
                            errors.push(ScenarioError::Rejected(unknown_key_error(key, None)));
                        }
                    }
                }
                let keys_empty = surface.keys.as_ref().is_some_and(|k| k.is_empty());
                let pads_empty = surface.pads.as_ref().is_none_or(|p| p.is_empty());
                if keys_empty
                    && surface.mouse_buttons.is_empty()
                    && pads_empty
                    && !single_bot.passive
                {
                    errors.push(ScenarioError::Rejected(
                        "raw_surface is empty — an explorer bot with no keys, no \
                         mouse buttons and no pads can do nothing (vacuous \
                         run; declare \"passive\": true for an intentional \
                         observe-only run)"
                            .into(),
                    ));
                }
                for button in &surface.mouse_buttons {
                    if normalize_mouse_button_name(button).is_none() {
                        errors.push(ScenarioError::Rejected(unknown_mouse_button_error(
                            button, None,
                        )));
                    }
                }
                if let Some(pads) = &surface.pads {
                    for pad in pads {
                        if normalize_gamepad_button_name(pad).is_none()
                            && normalize_gamepad_axis_name(pad).is_none()
                        {
                            let looks_like_axis = pad.contains("stick") || pad.contains("_z");
                            let msg = if looks_like_axis {
                                unknown_gamepad_axis_error(pad, None)
                            } else {
                                unknown_gamepad_button_error(pad, None)
                            };
                            errors.push(ScenarioError::Rejected(format!(
                                "raw_surface.pads: {msg} (also accepts gamepad axis names: \
                                 left_stick_x, left_stick_y, left_z, right_stick_x, \
                                 right_stick_y, right_z)"
                            )));
                        }
                    }
                }
            }
        }
        // Explorer v2: the scheduler drives input through the ActionQueue
        // and the old scripted-input systems stand down while that queue
        // exists — scripted key_presses/mouse/gamepad lists would be
        // accepted but never run, so reject them loudly.
        if single_bot.bot_type == BotType::Explorer
            && (!single_bot.key_presses.is_empty()
                || !single_bot.mouse_clicks.is_empty()
                || !single_bot.mouse_motion.is_empty()
                || !single_bot.mouse_scrolls.is_empty()
                || !single_bot.gamepad_connects.is_empty()
                || !single_bot.gamepad_buttons.is_empty()
                || !single_bot.gamepad_axes.is_empty())
        {
            errors.push(ScenarioError::Rejected(
                "an explorer bot drives input itself — scripted key_presses, \
                 mouse_clicks, mouse_motion, mouse_scrolls and gamepad inputs \
                 never run with an explorer bot; remove the scripted inputs \
                 (use raw_surface to narrow what the bot may try, or \
                 \"passive\": true for an observe-only run)"
                    .into(),
            ));
        }
    } // end: if let Some(single_bot)
}
