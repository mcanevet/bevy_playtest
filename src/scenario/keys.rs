// ---------------------------------------------------------------------------
// Key-name parsing (bevy-free: maps to canonical KeyCode names, not types)
// ---------------------------------------------------------------------------
/// Canonical key names accepted by scenarios. The in-process driver maps
/// these to `bevy_input::keyboard::KeyCode`; the schema layer only knows
/// strings, keeping `bevy_playtest` bevy-free.
pub const KNOWN_KEY_NAMES: &[&str] = &[
    "Space",
    "Enter",
    "Escape",
    "Tab",
    "Backspace",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "ShiftLeft",
    "ControlLeft",
    "AltLeft",
    "KeyA",
    "KeyB",
    "KeyC",
    "KeyD",
    "KeyE",
    "KeyF",
    "KeyG",
    "KeyH",
    "KeyI",
    "KeyJ",
    "KeyK",
    "KeyL",
    "KeyM",
    "KeyN",
    "KeyO",
    "KeyP",
    "KeyQ",
    "KeyR",
    "KeyS",
    "KeyT",
    "KeyU",
    "KeyV",
    "KeyW",
    "KeyX",
    "KeyY",
    "KeyZ",
    "Digit0",
    "Digit1",
    "Digit2",
    "Digit3",
    "Digit4",
    "Digit5",
    "Digit6",
    "Digit7",
    "Digit8",
    "Digit9",
];

/// Normalize a scenario key name to its canonical `KeyCode` spelling
/// (e.g. "w" -> "KeyW", "space" -> "Space"). Returns `None` for unknown
/// names. The driver converts the canonical name to a real KeyCode.
pub fn normalize_key_name(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    let canonical: &'static str = match lower.as_str() {
        "space" => "Space",
        "enter" | "return" => "Enter",
        "escape" | "esc" => "Escape",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "up" | "arrowup" => "ArrowUp",
        "down" | "arrowdown" => "ArrowDown",
        "left" | "arrowleft" => "ArrowLeft",
        "right" | "arrowright" => "ArrowRight",
        "shift" | "shiftleft" => "ShiftLeft",
        "ctrl" | "control" | "controlleft" => "ControlLeft",
        "alt" | "altleft" => "AltLeft",
        s => {
            // Accept "KeyA"-style names as well as bare letters and digits.
            if let Some(rest) = s.strip_prefix("key") {
                if rest.len() == 1 {
                    if let Some(c) = rest.chars().next() {
                        if c.is_ascii_lowercase() {
                            return letter_name(c);
                        }
                    }
                }
            }
            if let Some(rest) = s.strip_prefix("digit") {
                if rest.len() == 1 {
                    if let Some(c) = rest.chars().next() {
                        if c.is_ascii_digit() {
                            return digit_name(c);
                        }
                    }
                }
            }
            let mut chars = s.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            match c {
                'a'..='z' => return letter_name(c),
                '0'..='9' => return digit_name(c),
                _ => return None,
            }
        }
    };
    Some(canonical)
}

fn letter_name(c: char) -> Option<&'static str> {
    let idx = c as usize - 'a' as usize;
    KNOWN_KEY_NAMES
        .iter()
        .copied()
        .find(|n| {
            n.len() == 4
                && n.starts_with("Key")
                && n.as_bytes()[3] as char == c.to_ascii_uppercase()
        })
        .filter(|_| idx < 26)
}

fn digit_name(c: char) -> Option<&'static str> {
    KNOWN_KEY_NAMES
        .iter()
        .copied()
        .find(|n| n.len() == 6 && n.starts_with("Digit") && n.as_bytes()[5] as char == c)
}

/// The modifier keys a chord can be built from, canonical names,
/// emittable LEFT variants only. Super is deliberately absent:
/// `SuperLeft` is in neither the canonical key space nor the
/// writers, so a Super binding is unemittable everywhere (the
/// readers never name it, the scan never pairs it, the surface
/// would drop it anyway).
pub const CHORD_MODIFIERS: &[&str] = &["ControlLeft", "ShiftLeft", "AltLeft"];

/// Whether `name` is one of [`CHORD_MODIFIERS`].
pub fn is_chord_modifier(name: &str) -> bool {
    CHORD_MODIFIERS.contains(&name)
}

/// Normalize a chord's member list to ONE canonical form: the
/// modifiers first, in the order [`CHORD_MODIFIERS`] declares them,
/// then the other keys in a stable SORTED order, with duplicates
/// removed everywhere. Every chord producer (binding readers, the
/// source scan) runs its lists through this so the same chord
/// arrives at the surface as the same list whichever source spelled
/// it, whichever order the game bound it in, and however many
/// times a member was repeated — a chord order difference
/// (`[KeyS, ControlLeft]` vs `[ControlLeft, KeyS]`) is the same
/// chord, not two, and `[KeyS, KeyS]` is one key, not a chord.
pub fn normalize_chord_members(members: &[String]) -> Vec<String> {
    let mut out: Vec<&str> = CHORD_MODIFIERS
        .iter()
        .copied()
        .filter(|m| members.iter().any(|k| k == m))
        .collect();
    // The non-modifier members, sorted and deduped: pressing a key
    // twice in one chord press is one press.
    let mut keys: Vec<&str> = members
        .iter()
        .filter(|k| !is_chord_modifier(k))
        .map(|k| k.as_str())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    out.extend(keys);
    out.into_iter().map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// Review round 6, item 1: EVERY member normalizes — modifiers
    /// first, the other keys sorted, duplicates removed everywhere
    /// — so the same chord arrives as one list however it was
    /// spelled, and a repeated member is not a chord of two.
    #[test]
    fn chord_members_normalize_fully_sorted_and_deduped() {
        // Order among non-modifier keys does not make two chords.
        assert_eq!(
            normalize_chord_members(&members(&["ControlLeft", "KeyA", "KeyB"])),
            members(&["ControlLeft", "KeyA", "KeyB"])
        );
        assert_eq!(
            normalize_chord_members(&members(&["ControlLeft", "KeyB", "KeyA"])),
            members(&["ControlLeft", "KeyA", "KeyB"]),
            "non-modifier order normalizes too"
        );
        // Duplicates collapse everywhere.
        assert_eq!(
            normalize_chord_members(&members(&["KeyS", "KeyS"])),
            members(&["KeyS"]),
            "a repeated key is one key, not a chord"
        );
        assert_eq!(
            normalize_chord_members(&members(&["ShiftLeft", "KeyS", "KeyS", "ShiftLeft"])),
            members(&["ShiftLeft", "KeyS"])
        );
    }
}
