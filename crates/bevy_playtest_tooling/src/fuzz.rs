//! Cargo-fuzz support for arbitrary-encoded bot operations.
//!
//! This module lives in the unpublished `bevy_playtest_tooling` workspace
//! crate and is compiled without enabling the published crate's `takeover`
//! feature. It provides:
//!
//! - a compact, bounded byte encoding for [`Action`] values,
//! - a strict/lenient decoder that rejects malformed input without
//!   panicking or allocating past fixed caps,
//! - [`fuzz_encoded_ops`] / [`fuzz_encoded_ops_with`], which deliver the
//!   decoded actions through the harness's normal `ActionQueue` and input
//!   writers in a bounded game loop.
//!
//! # Encoding
//!
//! A buffer is a concatenation of at most [`MAX_ACTIONS`] operations. Each
//! operation starts with a one-byte tag followed by little-endian fields:
//!
//! | Tag | Action | Payload |
//! |-----|--------|---------|
//! | 0 | `Wait` | `u32 frames` |
//! | 1 | `Keys` | `u8 count`, `count` strings, `u32 hold` |
//! | 2 | `Click` | button string, `f32 x`, `f32 y`, `u8 count`, `u32 hold` |
//! | 3 | `Drag` | button string, `u8 points`, `points` × (`f32 x`, `f32 y`) |
//! | 4 | `Hover` | `f32 x`, `f32 y` |
//! | 5 | `Scroll` | `f32 x`, `f32 y`, `f32 dx`, `f32 dy` |
//! | 6 | `PadConnect` | none |
//! | 7 | `PadButton` | button string, `u32 hold` |
//! | 8 | `PadAxis` | axis string, `f32 value`, `u32 hold` |
//! | 9 | `Text` | text string |
//! | 10 | `ShiftClick` | button string, `f32 x`, `f32 y`, `u8 count`, `u32 hold` |
//! | 11 | `CtrlDrag` | button string, `u8 points`, `points` × (`f32 x`, `f32 y`) |
//!
//! A string is a `u8` byte length followed by that many UTF-8 bytes.
//! Counts, string lengths and coordinate values are all checked by the
//! decoder (and then by `Action::compile` before delivery), so malformed
//! bytes return an error or are ignored by the lenient stream decoder
//! instead of panicking. Non-finite floats are decoded faithfully and
//! rejected by the existing action compiler when delivery skips them.

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_time::{Time, TimeUpdateStrategy};
use bevy_transform::prelude::Transform;

use bevy_playtest::report::__internal::Action;
use bevy_playtest::report::__internal::{deliver_actions_system, ActionQueue};

/// Maximum operations decoded from one input buffer.
pub const MAX_ACTIONS: usize = 32;
/// Maximum keys in one `Keys` operation.
pub const MAX_KEYS: usize = 8;
/// Maximum points in one `Drag` operation.
pub const MAX_PATH_POINTS: usize = 64;
/// Maximum UTF-8 byte length of a decoded string field.
pub const MAX_STRING_BYTES: usize = 128;
/// Maximum frames one fuzz input runs before the harness stops waiting.
pub const MAX_FUZZ_FRAMES: u64 = 128;

/// Why an encoded operation stream could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The input ended in the middle of an operation or field.
    Truncated,
    /// The tag byte is not a known operation.
    UnknownTag(u8),
    /// More than [`MAX_ACTIONS`] operations were present.
    TooManyActions,
    /// A `Keys` operation declared more than [`MAX_KEYS`] keys.
    TooManyKeys,
    /// A `Drag` operation declared more than [`MAX_PATH_POINTS`] points.
    TooManyPathPoints,
    /// A string length exceeded [`MAX_STRING_BYTES`].
    StringTooLong,
    /// A string field was not valid UTF-8.
    InvalidUtf8,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => f.write_str("truncated operation stream"),
            Self::UnknownTag(tag) => write!(f, "unknown operation tag {tag}"),
            Self::TooManyActions => write!(f, "more than {MAX_ACTIONS} operations"),
            Self::TooManyKeys => write!(f, "more than {MAX_KEYS} keys in one operation"),
            Self::TooManyPathPoints => {
                write!(f, "more than {MAX_PATH_POINTS} points in one drag")
            }
            Self::StringTooLong => write!(f, "string longer than {MAX_STRING_BYTES} bytes"),
            Self::InvalidUtf8 => f.write_str("string is not valid UTF-8"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Result of leniently decoding a stream: every valid action before the
/// first malformed operation, plus the error that stopped decoding.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedActions {
    /// Valid actions decoded before the error (or all actions on success).
    pub actions: Vec<Action>,
    /// First decoding error, if the buffer was malformed or truncated.
    pub error: Option<DecodeError>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn read_u8(&mut self) -> Result<u8, DecodeError> {
        let byte = *self.bytes.get(self.pos).ok_or(DecodeError::Truncated)?;
        self.pos += 1;
        Ok(byte)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        if len > self.remaining() {
            return Err(DecodeError::Truncated);
        }
        let out = &self.bytes[self.pos..self.pos + len];
        self.pos += len;
        Ok(out)
    }

    fn read_u32(&mut self) -> Result<u32, DecodeError> {
        let mut raw = [0u8; 4];
        raw.copy_from_slice(self.read_bytes(4)?);
        Ok(u32::from_le_bytes(raw))
    }

    fn read_f32(&mut self) -> Result<f32, DecodeError> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    fn read_string(&mut self) -> Result<String, DecodeError> {
        let len = self.read_u8()? as usize;
        if len > MAX_STRING_BYTES {
            return Err(DecodeError::StringTooLong);
        }
        let bytes = self.read_bytes(len)?;
        let text = std::str::from_utf8(bytes).map_err(|_| DecodeError::InvalidUtf8)?;
        Ok(text.to_string())
    }

    fn read_action(&mut self) -> Result<Action, DecodeError> {
        let tag = self.read_u8()?;
        match tag {
            0 => Ok(Action::Wait {
                frames: self.read_u32()?,
            }),
            1 => {
                let count = self.read_u8()? as usize;
                if count > MAX_KEYS {
                    return Err(DecodeError::TooManyKeys);
                }
                let mut keys = Vec::with_capacity(count);
                for _ in 0..count {
                    keys.push(self.read_string()?);
                }
                let hold = self.read_u32()?;
                Ok(Action::Keys { keys, hold })
            }
            2 => {
                let button = self.read_string()?;
                let x = self.read_f32()?;
                let y = self.read_f32()?;
                let count = self.read_u8()?;
                let hold = self.read_u32()?;
                Ok(Action::Click {
                    button,
                    at: [x, y],
                    count,
                    hold,
                })
            }
            3 => {
                let button = self.read_string()?;
                let points = self.read_u8()? as usize;
                if points > MAX_PATH_POINTS {
                    return Err(DecodeError::TooManyPathPoints);
                }
                let mut path = Vec::with_capacity(points);
                for _ in 0..points {
                    let x = self.read_f32()?;
                    let y = self.read_f32()?;
                    path.push([x, y]);
                }
                Ok(Action::Drag { button, path })
            }
            4 => Ok(Action::Hover {
                at: [self.read_f32()?, self.read_f32()?],
            }),
            5 => Ok(Action::Scroll {
                at: [self.read_f32()?, self.read_f32()?],
                dx: self.read_f32()?,
                dy: self.read_f32()?,
            }),
            6 => Ok(Action::PadConnect),
            7 => Ok(Action::PadButton {
                button: self.read_string()?,
                hold: self.read_u32()?,
            }),
            8 => Ok(Action::PadAxis {
                axis: self.read_string()?,
                value: self.read_f32()?,
                hold: self.read_u32()?,
            }),
            9 => Ok(Action::Text {
                text: self.read_string()?,
            }),
            10 => {
                let button = self.read_string()?;
                let x = self.read_f32()?;
                let y = self.read_f32()?;
                let count = self.read_u8()?;
                let hold = self.read_u32()?;
                Ok(Action::ShiftClick {
                    button,
                    at: [x, y],
                    count,
                    hold,
                })
            }
            11 => {
                let button = self.read_string()?;
                let points = self.read_u8()? as usize;
                if points > MAX_PATH_POINTS {
                    return Err(DecodeError::TooManyPathPoints);
                }
                let mut path = Vec::with_capacity(points);
                for _ in 0..points {
                    let x = self.read_f32()?;
                    let y = self.read_f32()?;
                    path.push([x, y]);
                }
                Ok(Action::CtrlDrag { button, path })
            }
            other => Err(DecodeError::UnknownTag(other)),
        }
    }
}

/// Decode a complete operation stream strictly. Any malformed or trailing
/// byte is an error; an empty buffer decodes to an empty action list.
pub fn decode_actions(bytes: &[u8]) -> Result<Vec<Action>, DecodeError> {
    let decoded = decode_actions_lossy(bytes);
    match decoded.error {
        Some(error) => Err(error),
        None => Ok(decoded.actions),
    }
}

/// Decode as many valid operations as possible, returning the valid prefix
/// and the first error. Malformed operations are discarded, never panicked
/// on. Stops after [`MAX_ACTIONS`] valid actions.
pub fn decode_actions_lossy(bytes: &[u8]) -> DecodedActions {
    let mut reader = Reader::new(bytes);
    let mut actions = Vec::new();
    let mut error = None;
    while reader.remaining() > 0 {
        if actions.len() >= MAX_ACTIONS {
            error = Some(DecodeError::TooManyActions);
            break;
        }
        match reader.read_action() {
            Ok(action) => actions.push(action),
            Err(err) => {
                error = Some(err);
                // The malformed operation is ignored; its partial bytes are
                // not reinterpreted as a new operation.
                break;
            }
        }
    }
    DecodedActions { actions, error }
}

fn write_string(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    assert!(
        bytes.len() <= MAX_STRING_BYTES,
        "string exceeds encoding cap"
    );
    out.push(bytes.len() as u8);
    out.extend_from_slice(bytes);
}

fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_bits().to_le_bytes());
}

fn write_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Encode actions with the compact encoding documented at module level.
///
/// This helper is intended for tests, seed corpora and minimizers. Values
/// beyond the decoder caps (or strings longer than [`MAX_STRING_BYTES`])
/// violate the encoding contract and panic in this convenience encoder;
/// the decoder itself never panics on arbitrary bytes.
pub fn encode_actions(actions: &[Action]) -> Vec<u8> {
    assert!(actions.len() <= MAX_ACTIONS, "too many actions to encode");
    let mut out = Vec::new();
    for action in actions {
        match action {
            Action::Wait { frames } => {
                out.push(0);
                write_u32(&mut out, *frames);
            }
            Action::Keys { keys, hold } => {
                assert!(keys.len() <= MAX_KEYS, "too many keys to encode");
                out.push(1);
                out.push(keys.len() as u8);
                for key in keys {
                    write_string(&mut out, key);
                }
                write_u32(&mut out, *hold);
            }
            Action::Click {
                button,
                at,
                count,
                hold,
            } => {
                out.push(2);
                write_string(&mut out, button);
                write_f32(&mut out, at[0]);
                write_f32(&mut out, at[1]);
                out.push(*count);
                write_u32(&mut out, *hold);
            }
            Action::Drag { button, path } => {
                assert!(
                    path.len() <= MAX_PATH_POINTS,
                    "too many path points to encode"
                );
                out.push(3);
                write_string(&mut out, button);
                out.push(path.len() as u8);
                for point in path {
                    write_f32(&mut out, point[0]);
                    write_f32(&mut out, point[1]);
                }
            }
            Action::Hover { at } => {
                out.push(4);
                write_f32(&mut out, at[0]);
                write_f32(&mut out, at[1]);
            }
            Action::Scroll { at, dx, dy } => {
                out.push(5);
                write_f32(&mut out, at[0]);
                write_f32(&mut out, at[1]);
                write_f32(&mut out, *dx);
                write_f32(&mut out, *dy);
            }
            Action::PadConnect => out.push(6),
            Action::PadButton { button, hold } => {
                out.push(7);
                write_string(&mut out, button);
                write_u32(&mut out, *hold);
            }
            Action::PadAxis { axis, value, hold } => {
                out.push(8);
                write_string(&mut out, axis);
                write_f32(&mut out, *value);
                write_u32(&mut out, *hold);
            }
            Action::Text { text } => {
                out.push(9);
                write_string(&mut out, text);
            }
            Action::ShiftClick {
                button,
                at,
                count,
                hold,
            } => {
                out.push(10);
                write_string(&mut out, button);
                write_f32(&mut out, at[0]);
                write_f32(&mut out, at[1]);
                out.push(*count);
                write_u32(&mut out, *hold);
            }
            Action::CtrlDrag { button, path } => {
                assert!(
                    path.len() <= MAX_PATH_POINTS,
                    "too many path points to encode"
                );
                out.push(11);
                write_string(&mut out, button);
                out.push(path.len() as u8);
                for point in path {
                    write_f32(&mut out, point[0]);
                    write_f32(&mut out, point[1]);
                }
            }
        }
    }
    out
}

/// Summary of one bounded fuzz-harness run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzSummary {
    /// Number of valid actions decoded and queued.
    pub decoded_actions: usize,
    /// Number of actions queued (same as `decoded_actions`; explicit for
    /// callers recording delivery counts).
    pub queued_actions: usize,
    /// Tail error of the decoder, if a malformed operation was ignored.
    pub decode_error: Option<DecodeError>,
    /// Frames actually executed by the harness loop.
    pub frames_run: u64,
}

/// Feed arbitrary bytes through the decoder and the harness's normal
/// action delivery path in a small in-memory app.
///
/// Decoding is lenient: a malformed tail is ignored and any valid prefix
/// is still delivered. The loop runs at most [`MAX_FUZZ_FRAMES`] frames,
/// stopping as soon as the queue is idle, and panics if a game transforms
/// a `Transform` to a non-finite value (an invariant the fuzzer should
/// report).
pub fn fuzz_encoded_ops(bytes: &[u8]) -> FuzzSummary {
    fuzz_encoded_ops_with(bytes, |_| {})
}

/// Same as [`fuzz_encoded_ops`], with a callback to install game systems
/// or resources on the fresh app before the bounded loop starts.
pub fn fuzz_encoded_ops_with<F>(bytes: &[u8], build: F) -> FuzzSummary
where
    F: FnOnce(&mut App),
{
    let decoded = decode_actions_lossy(bytes);
    let mut app = App::new();
    app.insert_resource(bevy_playtest::report::__internal::RunState::default());
    app.insert_resource(bevy_playtest::report::__internal::CursorInputResource::default());
    app.insert_resource(bevy_playtest::report::__internal::KeyboardModifierState::default());
    app.insert_resource(bevy_playtest::report::__internal::InputDeliveryLedger::default());
    // Mirror run_scenario's resource seeding so game systems installed by
    // the callback can read Time and the standard input resources without
    // parameter-validation panics.
    if app.world().get_resource::<Time>().is_none() {
        app.insert_resource(Time::<()>::default());
    }
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f64(1.0 / 60.0),
    ));
    bevy_playtest::report::__internal::prepare_channels(&mut app);
    let mut queue = ActionQueue::default();
    queue.set_frame_base(0);
    for action in &decoded.actions {
        queue.push(action.clone());
    }
    app.insert_resource(queue);
    app.add_systems(Update, deliver_actions_system);
    build(&mut app);

    let mut frames_run = 0u64;
    while frames_run < MAX_FUZZ_FRAMES {
        app.update();
        frames_run += 1;
        let idle = app
            .world()
            .get_resource::<ActionQueue>()
            .is_some_and(ActionQueue::is_idle);
        if idle {
            break;
        }
    }

    let mut transforms = app
        .world_mut()
        .query_filtered::<&Transform, Without<bevy_playtest::report::__internal::HarnessInjected>>(
        );
    for transform in transforms.iter(app.world()) {
        assert!(
            transform.translation.is_finite()
                && transform.rotation.is_finite()
                && transform.scale.is_finite(),
            "fuzz input drove a Transform non-finite: {transform:?}"
        );
    }

    FuzzSummary {
        decoded_actions: decoded.actions.len(),
        queued_actions: decoded.actions.len(),
        decode_error: decoded.error,
        frames_run,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_actions() -> Vec<Action> {
        vec![
            Action::Wait { frames: 3 },
            Action::Keys {
                keys: vec!["ControlLeft".into(), "KeyS".into()],
                hold: 2,
            },
            Action::Click {
                button: "left".into(),
                at: [12.5, -4.0],
                count: 2,
                hold: 1,
            },
            Action::Drag {
                button: "left".into(),
                path: vec![[0.0, 0.0], [5.0, 5.0]],
            },
            Action::Hover { at: [1.0, 2.0] },
            Action::Scroll {
                at: [3.0, 4.0],
                dx: 0.0,
                dy: -1.5,
            },
            Action::PadConnect,
            Action::PadButton {
                button: "south".into(),
                hold: 4,
            },
            Action::PadAxis {
                axis: "left_stick_x".into(),
                value: -0.5,
                hold: 2,
            },
            Action::Text {
                text: "Hi 42".into(),
            },
            Action::ShiftClick {
                button: "left".into(),
                at: [1.0, 2.0],
                count: 1,
                hold: 1,
            },
            Action::CtrlDrag {
                button: "left".into(),
                path: vec![[0.0, 0.0], [5.0, 5.0]],
            },
        ]
    }

    #[test]
    fn all_action_variants_round_trip() {
        let actions = sample_actions();
        let encoded = encode_actions(&actions);
        assert_eq!(decode_actions(&encoded).unwrap(), actions);
        let lenient = decode_actions_lossy(&encoded);
        assert_eq!(lenient.actions, actions);
        assert_eq!(lenient.error, None);
    }

    #[test]
    fn empty_stream_is_valid() {
        assert_eq!(decode_actions(&[]).unwrap(), Vec::new());
        let lenient = decode_actions_lossy(&[]);
        assert!(lenient.actions.is_empty());
        assert_eq!(lenient.error, None);
    }

    #[test]
    fn every_truncation_is_rejected_without_panicking() {
        let actions = sample_actions();
        let encoded = encode_actions(&actions);
        assert_eq!(decode_actions(&encoded[..0]), Ok(Vec::new()));
        for cut in 1..encoded.len() {
            let prefix = &encoded[..cut];
            let strict = decode_actions(prefix);
            let lenient = decode_actions_lossy(prefix);
            // A cut on an operation boundary is a valid shorter stream;
            // every other cut must be rejected, and neither path may panic.
            if let Ok(decoded) = strict {
                assert_eq!(decoded, lenient.actions);
                assert!(lenient.error.is_none());
                assert_eq!(decoded, actions[..decoded.len()]);
            } else {
                assert!(lenient.error.is_some());
                assert_eq!(actions[..lenient.actions.len()], lenient.actions[..]);
                assert!(lenient.actions.len() < actions.len());
            }
        }
    }

    #[test]
    fn invalid_utf8_and_unknown_tags_are_errors() {
        // Text action with invalid UTF-8 payload.
        let bad_utf8 = [9, 1, 0xff];
        assert_eq!(decode_actions(&bad_utf8), Err(DecodeError::InvalidUtf8));
        assert_eq!(
            decode_actions_lossy(&bad_utf8).error,
            Some(DecodeError::InvalidUtf8)
        );
        assert_eq!(decode_actions(&[255]), Err(DecodeError::UnknownTag(255)));
        // Length prefix beyond the string cap.
        assert_eq!(decode_actions(&[9, 129]), Err(DecodeError::StringTooLong));
        // Declared point count beyond the path cap.
        let mut too_many_points = vec![3, 4, b'l', b'e', b'f', b't'];
        too_many_points.push((MAX_PATH_POINTS + 1) as u8);
        assert_eq!(
            decode_actions(&too_many_points),
            Err(DecodeError::TooManyPathPoints)
        );
    }

    #[test]
    fn action_count_is_capped() {
        let wait = encode_actions(&[Action::Wait { frames: 1 }]);
        let mut bytes = Vec::new();
        for _ in 0..=MAX_ACTIONS {
            bytes.extend_from_slice(&wait);
        }
        let lenient = decode_actions_lossy(&bytes);
        assert_eq!(lenient.actions.len(), MAX_ACTIONS);
        assert_eq!(lenient.error, Some(DecodeError::TooManyActions));
        assert_eq!(decode_actions(&bytes), Err(DecodeError::TooManyActions));
    }

    #[test]
    fn malformed_tail_is_ignored_after_valid_prefix() {
        let mut bytes = encode_actions(&[Action::Wait { frames: 2 }]);
        bytes.extend_from_slice(&[2, 4, b'l', b'e', b'f', b't']); // truncated Click
        let lenient = decode_actions_lossy(&bytes);
        assert_eq!(lenient.actions, vec![Action::Wait { frames: 2 }]);
        assert_eq!(lenient.error, Some(DecodeError::Truncated));
        assert_eq!(decode_actions(&bytes), Err(DecodeError::Truncated));
    }

    #[test]
    fn pseudo_random_bytes_never_panic() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        for len in 0..96usize {
            for _ in 0..32 {
                let mut bytes = vec![0u8; len];
                for byte in &mut bytes {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    *byte = state as u8;
                }
                let _ = decode_actions(&bytes);
                let _ = decode_actions_lossy(&bytes);
            }
        }
    }

    #[test]
    fn malformed_encoded_input_hits_harness_safely() {
        let summary = fuzz_encoded_ops(&[255, 0xff, 0xff]);
        assert_eq!(summary.decoded_actions, 0);
        assert_eq!(summary.decode_error, Some(DecodeError::UnknownTag(255)));
        assert!(summary.frames_run >= 1);
    }

    #[test]
    fn valid_encoded_actions_run_through_delivery() {
        let bytes = encode_actions(&[
            Action::Keys {
                keys: vec!["KeyW".into()],
                hold: 2,
            },
            Action::Click {
                button: "left".into(),
                at: [10.0, 20.0],
                count: 1,
                hold: 1,
            },
            Action::Wait { frames: 2 },
        ]);
        let summary = fuzz_encoded_ops(&bytes);
        assert_eq!(summary.decoded_actions, 3);
        assert_eq!(summary.decode_error, None);
        assert!(summary.frames_run >= 3);
    }

    #[test]
    fn callback_game_system_can_read_time_and_input_resources() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let saw_loop_resources = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saw_loop_resources);
        let bytes = encode_actions(&[Action::Wait { frames: 1 }]);
        let summary = fuzz_encoded_ops_with(&bytes, move |app| {
            app.add_systems(
                Update,
                move |time: Res<Time>,
                      keys: Res<
                    bevy_input::prelude::ButtonInput<bevy_input::keyboard::KeyCode>,
                >,
                      cursor: Res<bevy_playtest::report::__internal::CursorInputResource>| {
                    let _ = (
                        time.delta(),
                        keys.pressed(bevy_input::keyboard::KeyCode::KeyW),
                    );
                    let _ = cursor.position();
                    flag.store(true, Ordering::SeqCst);
                },
            );
        });
        assert_eq!(summary.decoded_actions, 1);
        assert!(saw_loop_resources.load(Ordering::SeqCst));
    }

    #[test]
    fn non_finite_coordinates_are_skipped_by_compile() {
        let mut bytes = vec![4]; // Hover
        bytes.extend_from_slice(&f32::NAN.to_bits().to_le_bytes());
        bytes.extend_from_slice(&0.0f32.to_bits().to_le_bytes());
        let summary = fuzz_encoded_ops(&bytes);
        assert_eq!(summary.decoded_actions, 1);
        assert_eq!(summary.decode_error, None);
    }
}
