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
