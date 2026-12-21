//! The action language every bot speaks.
//!
//! An [`Action`] is one thing a player does: press keys (one key, a
//! chord, or a hold of a given length), click (once or a double-click),
//! drag along a path, hover, scroll, use a gamepad, or type text. A bot
//! decides WHICH action to take; the internal `compile` step turns it
//! into a timeline of low-level `Op`s, one or more per frame, that the
//! delivery system writes through the faithful input writers.
//!
//! Actions are plain data: the sequence a run took is its replay, its
//! minimizer input and its repro, whichever bot chose it.
//!
//! Positions are logical window pixels, the unit the cursor uses.

use bevy_input::gamepad::{GamepadAxis, GamepadButton};
use bevy_input::keyboard::KeyCode;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use serde::{Deserialize, Serialize};

use super::adapter::{
    gamepad_axis_from_canonical, gamepad_button_from_canonical, keycode_from_canonical,
    mouse_button_from_canonical,
};

/// Frames between the two clicks of a double-click (release to
/// press): well inside any game's double-click window at 60 tps.
pub(crate) const DOUBLE_CLICK_GAP: u32 = 2;

/// Longest `hold` or `wait`, in frames (over four hours at 60 tps):
/// keeps every timeline's frame arithmetic far from `u32` overflow.
pub(crate) const MAX_FRAMES: u32 = 1_000_000;

/// `frames` clamped up to 1, or an error past [`MAX_FRAMES`].
fn duration(field: &str, frames: u32) -> Result<u32, String> {
    if frames > MAX_FRAMES {
        return Err(format!(
            "{field} {frames} is longer than {MAX_FRAMES} frames"
        ));
    }
    Ok(frames.max(1))
}

/// One thing a player does. Names are the canonical ones the
/// scenario schema uses (`KeyA`, `left`, `south`, `left_stick_x`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// Press `keys` in order on one frame, hold them `hold` frames,
    /// release them in reverse order. One key is a plain press; a
    /// modifier first makes a chord (`ControlLeft`, `KeyS`).
    Keys { keys: Vec<String>, hold: u32 },
    /// Move the cursor to `at`, then click `count` times (2 is a
    /// double-click), each press held `hold` frames.
    Click {
        button: String,
        at: [f32; 2],
        count: u8,
        hold: u32,
    },
    /// Move the cursor to the first point, press, move through the
    /// rest one point per frame, release the frame after the last
    /// (games that pan while the button is held see every segment).
    Drag { button: String, path: Vec<[f32; 2]> },
    /// Move the cursor to `at` and leave it there.
    Hover { at: [f32; 2] },
    /// Move the cursor to `at`, then scroll by `dx`, `dy` lines.
    Scroll { at: [f32; 2], dx: f32, dy: f32 },
    /// Connect the virtual gamepad the pad actions drive.
    PadConnect,
    /// Hold Shift, move the cursor to `at`, then click `count` times
    /// (2 is a double-click), each press held `hold` frames, releasing
    /// Shift one frame after the last click.
    ShiftClick {
        button: String,
        at: [f32; 2],
        count: u8,
        hold: u32,
    },
    /// Hold Ctrl while dragging `button` along `path`, releasing Ctrl
    /// one frame after the drag.
    CtrlDrag { button: String, path: Vec<[f32; 2]> },
    /// Press a gamepad button for `hold` frames.
    PadButton { button: String, hold: u32 },
    /// Move a gamepad axis to `value`, hold it `hold` frames, then
    /// return it to rest.
    PadAxis { axis: String, value: f32, hold: u32 },
    /// Type `text`, one key press per character (US layout: letters,
    /// digits and space; uppercase holds Shift).
    Text { text: String },
    /// Do nothing for `frames` frames.
    Wait { frames: u32 },
}

/// Stable names for every input kind the action language can express,
/// in report order. Coverage reports compare exercised kinds against
/// this universe so an input family the bot never tried is visible.
pub(crate) const INPUT_KIND_NAMES: &[&str] = &[
    "key_press",
    "chord",
    "click",
    "double_click",
    "drag",
    "shift_click",
    "ctrl_drag",
    "hover",
    "scroll",
    "pad_connect",
    "pad_button",
    "pad_axis",
    "text",
    "wait",
];

impl Action {
    /// Stable report name of this action's input kind.
    pub(crate) fn input_kind(&self) -> &'static str {
        match self {
            Action::Keys { keys, .. } if keys.len() > 1 => "chord",
            Action::Keys { .. } => "key_press",
            Action::Click { count, .. } if *count > 1 => "double_click",
            Action::Click { .. } => "click",
            Action::Drag { .. } => "drag",
            Action::ShiftClick { .. } => "shift_click",
            Action::CtrlDrag { .. } => "ctrl_drag",
            Action::Hover { .. } => "hover",
            Action::Scroll { .. } => "scroll",
            Action::PadConnect => "pad_connect",
            Action::PadButton { .. } => "pad_button",
            Action::PadAxis { .. } => "pad_axis",
            Action::Text { .. } => "text",
            Action::Wait { .. } => "wait",
        }
    }
}

/// One low-level input write.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Op {
    Key(KeyCode, bool),
    Button(MouseButton, bool),
    Cursor(Vec2),
    Wheel(f32, f32),
    PadConnect,
    PadButton(GamepadButton, f32),
    PadAxis(GamepadAxis, f32),
}

/// An action compiled to its timeline: `(frame offset, op)` pairs in
/// delivery order, and how many frames the action occupies.
#[derive(Debug, PartialEq)]
pub(crate) struct Timeline {
    pub(crate) ops: Vec<(u32, Op)>,
    pub(crate) frames: u32,
}

fn key(name: &str) -> Result<KeyCode, String> {
    keycode_from_canonical(name).ok_or_else(|| format!("unknown key '{name}'"))
}

fn button(name: &str) -> Result<MouseButton, String> {
    mouse_button_from_canonical(name).ok_or_else(|| format!("unknown mouse button '{name}'"))
}

fn pad_button(name: &str) -> Result<GamepadButton, String> {
    gamepad_button_from_canonical(name).ok_or_else(|| format!("unknown gamepad button '{name}'"))
}

fn pad_axis(name: &str) -> Result<GamepadAxis, String> {
    gamepad_axis_from_canonical(name).ok_or_else(|| format!("unknown gamepad axis '{name}'"))
}

/// The key that types `c`, and whether it needs Shift.
fn key_for_char(c: char) -> Result<(KeyCode, bool), String> {
    let name = match c {
        'a'..='z' | 'A'..='Z' => format!("Key{}", c.to_ascii_uppercase()),
        '0'..='9' => format!("Digit{c}"),
        ' ' => "Space".to_string(),
        _ => return Err(format!("cannot type '{c}': only letters, digits and space")),
    };
    Ok((key(&name)?, c.is_ascii_uppercase()))
}

/// A cursor position; NaN or infinite coordinates are errors (they
/// would poison the cursor state and cannot round-trip through JSON).
/// Positions outside the window are allowed: a bot may aim at edges.
fn at(p: [f32; 2]) -> Result<Vec2, String> {
    let v = Vec2::new(p[0], p[1]);
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("position {p:?} is not finite"))
    }
}

/// Compile `action` to its timeline. Errors name the unknown key,
/// button or axis, or the malformed field.
pub(crate) fn compile(action: &Action) -> Result<Timeline, String> {
    let mut ops: Vec<(u32, Op)> = Vec::new();
    let frames = match action {
        Action::Keys { keys, hold } => {
            if keys.is_empty() {
                return Err("keys: at least one key".into());
            }
            let hold = duration("hold", *hold)?;
            let codes = keys.iter().map(|k| key(k)).collect::<Result<Vec<_>, _>>()?;
            ops.extend(codes.iter().map(|&c| (0, Op::Key(c, true))));
            ops.extend(codes.iter().rev().map(|&c| (hold, Op::Key(c, false))));
            hold + 1
        }
        Action::Click {
            button: b,
            at: p,
            count,
            hold,
        } => {
            if *count == 0 {
                return Err("click: count must be at least 1".into());
            }
            let b = button(b)?;
            let hold = duration("hold", *hold)?;
            // Hover first: picking and `Interaction` see the pointer
            // over the target before the press, as with a real mouse.
            ops.push((0, Op::Cursor(at(*p)?)));
            let mut t = 1;
            for i in 0..*count {
                if i > 0 {
                    t += DOUBLE_CLICK_GAP;
                }
                ops.push((t, Op::Button(b, true)));
                t += hold;
                ops.push((t, Op::Button(b, false)));
            }
            t + 1
        }
        Action::Drag { button: b, path } => {
            if path.len() < 2 {
                return Err("drag: the path needs at least two points".into());
            }
            let b = button(b)?;
            ops.push((0, Op::Cursor(at(path[0])?)));
            ops.push((1, Op::Button(b, true)));
            let mut t = 1;
            for p in &path[1..] {
                t += 1;
                ops.push((t, Op::Cursor(at(*p)?)));
            }
            ops.push((t + 1, Op::Button(b, false)));
            t + 2
        }
        Action::ShiftClick {
            button: b,
            at: p,
            count,
            hold,
        } => {
            if *count == 0 {
                return Err("shift_click: count must be at least 1".into());
            }
            let b = button(b)?;
            let hold = duration("hold", *hold)?;
            ops.push((0, Op::Cursor(at(*p)?)));
            ops.push((0, Op::Key(KeyCode::ShiftLeft, true)));
            let mut t = 1;
            for i in 0..*count {
                if i > 0 {
                    t += DOUBLE_CLICK_GAP;
                }
                ops.push((t, Op::Button(b, true)));
                t += hold;
                ops.push((t, Op::Button(b, false)));
            }
            ops.push((t + 1, Op::Key(KeyCode::ShiftLeft, false)));
            t + 2
        }
        Action::CtrlDrag { button: b, path } => {
            if path.len() < 2 {
                return Err("ctrl_drag: the path needs at least two points".into());
            }
            let b = button(b)?;
            ops.push((0, Op::Cursor(at(path[0])?)));
            ops.push((0, Op::Key(KeyCode::ControlLeft, true)));
            ops.push((1, Op::Button(b, true)));
            let mut t = 1;
            for p in &path[1..] {
                t += 1;
                ops.push((t, Op::Cursor(at(*p)?)));
            }
            ops.push((t + 1, Op::Button(b, false)));
            ops.push((t + 2, Op::Key(KeyCode::ControlLeft, false)));
            t + 3
        }
        Action::Hover { at: p } => {
            ops.push((0, Op::Cursor(at(*p)?)));
            1
        }
        Action::Scroll { at: p, dx, dy } => {
            if !(dx.is_finite() && dy.is_finite()) {
                return Err(format!("scroll: delta ({dx}, {dy}) is not finite"));
            }
            ops.push((0, Op::Cursor(at(*p)?)));
            ops.push((1, Op::Wheel(*dx, *dy)));
            2
        }
        Action::PadConnect => {
            ops.push((0, Op::PadConnect));
            1
        }
        Action::PadButton { button: b, hold } => {
            let b = pad_button(b)?;
            let hold = duration("hold", *hold)?;
            ops.push((0, Op::PadButton(b, 1.0)));
            ops.push((hold, Op::PadButton(b, 0.0)));
            hold + 1
        }
        Action::PadAxis { axis, value, hold } => {
            if !(-1.0..=1.0).contains(value) {
                return Err(format!("pad_axis: value {value} is outside -1..=1"));
            }
            let a = pad_axis(axis)?;
            let hold = duration("hold", *hold)?;
            ops.push((0, Op::PadAxis(a, *value)));
            ops.push((hold, Op::PadAxis(a, 0.0)));
            hold + 1
        }
        Action::Text { text } => {
            if text.is_empty() {
                return Err("text: nothing to type".into());
            }
            // Two frames per character: press, then release, so every
            // character is its own `just_pressed`.
            let mut t = 0;
            for c in text.chars() {
                let (code, shift) = key_for_char(c)?;
                if shift {
                    ops.push((t, Op::Key(KeyCode::ShiftLeft, true)));
                }
                ops.push((t, Op::Key(code, true)));
                ops.push((t + 1, Op::Key(code, false)));
                if shift {
                    ops.push((t + 1, Op::Key(KeyCode::ShiftLeft, false)));
                }
                t += 2;
            }
            t
        }
        Action::Wait { frames } => duration("wait", *frames)?,
    };
    Ok(Timeline { ops, frames })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(action: Action) -> Vec<(u32, Op)> {
        compile(&action).expect("compiles").ops
    }

    #[test]
    fn a_chord_presses_in_order_and_releases_in_reverse() {
        let t = compile(&Action::Keys {
            keys: vec!["ControlLeft".into(), "KeyS".into()],
            hold: 3,
        })
        .unwrap();
        assert_eq!(
            t.ops,
            vec![
                (0, Op::Key(KeyCode::ControlLeft, true)),
                (0, Op::Key(KeyCode::KeyS, true)),
                (3, Op::Key(KeyCode::KeyS, false)),
                (3, Op::Key(KeyCode::ControlLeft, false)),
            ]
        );
        assert_eq!(t.frames, 4);
    }

    #[test]
    fn a_double_click_hovers_then_clicks_twice() {
        let o = ops(Action::Click {
            button: "left".into(),
            at: [10.0, 20.0],
            count: 2,
            hold: 1,
        });
        let l = MouseButton::Left;
        assert_eq!(
            o,
            vec![
                (0, Op::Cursor(Vec2::new(10.0, 20.0))),
                (1, Op::Button(l, true)),
                (2, Op::Button(l, false)),
                (2 + DOUBLE_CLICK_GAP, Op::Button(l, true)),
                (3 + DOUBLE_CLICK_GAP, Op::Button(l, false)),
            ]
        );
    }

    #[test]
    fn a_drag_presses_at_the_start_and_releases_at_the_end() {
        let o = ops(Action::Drag {
            button: "left".into(),
            path: vec![[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]],
        });
        let l = MouseButton::Left;
        assert_eq!(
            o,
            vec![
                (0, Op::Cursor(Vec2::ZERO)),
                (1, Op::Button(l, true)),
                (2, Op::Cursor(Vec2::new(5.0, 0.0))),
                (3, Op::Cursor(Vec2::new(10.0, 0.0))),
                (4, Op::Button(l, false)),
            ]
        );
    }

    #[test]
    fn shift_click_holds_shift_across_the_click() {
        let o = ops(Action::ShiftClick {
            button: "left".into(),
            at: [10.0, 20.0],
            count: 1,
            hold: 1,
        });
        let l = MouseButton::Left;
        assert_eq!(
            o,
            vec![
                (0, Op::Cursor(Vec2::new(10.0, 20.0))),
                (0, Op::Key(KeyCode::ShiftLeft, true)),
                (1, Op::Button(l, true)),
                (2, Op::Button(l, false)),
                (3, Op::Key(KeyCode::ShiftLeft, false)),
            ]
        );
    }

    #[test]
    fn ctrl_drag_holds_ctrl_across_the_drag() {
        let o = ops(Action::CtrlDrag {
            button: "left".into(),
            path: vec![[0.0, 0.0], [10.0, 0.0]],
        });
        let l = MouseButton::Left;
        assert_eq!(
            o,
            vec![
                (0, Op::Cursor(Vec2::ZERO)),
                (0, Op::Key(KeyCode::ControlLeft, true)),
                (1, Op::Button(l, true)),
                (2, Op::Cursor(Vec2::new(10.0, 0.0))),
                (3, Op::Button(l, false)),
                (4, Op::Key(KeyCode::ControlLeft, false)),
            ]
        );
    }

    #[test]
    fn text_holds_shift_for_uppercase() {
        let o = ops(Action::Text { text: "Hi".into() });
        assert_eq!(
            o,
            vec![
                (0, Op::Key(KeyCode::ShiftLeft, true)),
                (0, Op::Key(KeyCode::KeyH, true)),
                (1, Op::Key(KeyCode::KeyH, false)),
                (1, Op::Key(KeyCode::ShiftLeft, false)),
                (2, Op::Key(KeyCode::KeyI, true)),
                (3, Op::Key(KeyCode::KeyI, false)),
            ]
        );
    }

    #[test]
    fn a_pad_axis_returns_to_rest() {
        let o = ops(Action::PadAxis {
            axis: "left_stick_x".into(),
            value: -1.0,
            hold: 5,
        });
        assert_eq!(
            o,
            vec![
                (0, Op::PadAxis(GamepadAxis::LeftStickX, -1.0)),
                (5, Op::PadAxis(GamepadAxis::LeftStickX, 0.0)),
            ]
        );
    }

    #[test]
    fn unknown_names_and_malformed_actions_are_errors() {
        let bad = [
            Action::Keys {
                keys: vec!["NoSuchKey".into()],
                hold: 1,
            },
            Action::Keys {
                keys: vec![],
                hold: 1,
            },
            Action::Click {
                button: "left".into(),
                at: [0.0, 0.0],
                count: 0,
                hold: 1,
            },
            Action::Drag {
                button: "left".into(),
                path: vec![[0.0, 0.0]],
            },
            Action::ShiftClick {
                button: "left".into(),
                at: [0.0, 0.0],
                count: 0,
                hold: 1,
            },
            Action::CtrlDrag {
                button: "left".into(),
                path: vec![[0.0, 0.0]],
            },
            Action::PadAxis {
                axis: "left_stick_x".into(),
                value: 2.0,
                hold: 1,
            },
            Action::Text { text: "é".into() },
            Action::Keys {
                keys: vec!["KeyW".into()],
                hold: u32::MAX,
            },
            Action::Wait { frames: u32::MAX },
            Action::Hover {
                at: [f32::NAN, 0.0],
            },
            Action::Drag {
                button: "left".into(),
                path: vec![[0.0, 0.0], [f32::INFINITY, 0.0]],
            },
            Action::Scroll {
                at: [0.0, 0.0],
                dx: 0.0,
                dy: f32::NAN,
            },
            Action::PadAxis {
                axis: "left_stick_x".into(),
                value: f32::NAN,
                hold: 1,
            },
        ];
        for a in bad {
            assert!(compile(&a).is_err(), "{a:?} must not compile");
        }
    }

    #[test]
    fn actions_round_trip_through_json() {
        let a = Action::Click {
            button: "left".into(),
            at: [1.5, 2.5],
            count: 1,
            hold: 2,
        };
        let json = serde_json::to_string(&a).unwrap();
        assert!(json.contains(r#""kind":"click""#), "{json}");
        assert_eq!(serde_json::from_str::<Action>(&json).unwrap(), a);
    }
}
