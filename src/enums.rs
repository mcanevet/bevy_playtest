//! Type-safe enums replacing stringly-typed fields.
//!
//! All enums use `#[serde(rename_all = "...")]` so JSON serialization
//! is stable across releases.

use serde::{Deserialize, Serialize};

/// Bot types (scripted, explorer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotType {
    Scripted,
    Explorer,
}

impl std::fmt::Display for BotType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Scripted => "scripted",
            Self::Explorer => "explorer",
        };
        f.write_str(s)
    }
}

/// Invariant rule types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvariantRule {
    NodesInBounds,
    ComponentCheck,
    ResourceCheck,
    StagnantResource,
    PairwiseSeparation,
    Tracks,
    Response,
    DanglingEntityRef,
}

impl InvariantRule {
    /// The finding rule this invariant reports under (same name).
    pub fn as_rule(self) -> crate::rules::Rule {
        crate::rules::Rule::from_name(&self.to_string())
            .expect("every invariant rule has a finding rule of the same name")
    }
}

impl std::fmt::Display for InvariantRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NodesInBounds => f.write_str("nodes_in_bounds"),
            Self::ComponentCheck => f.write_str("component_check"),
            Self::ResourceCheck => f.write_str("resource_check"),
            Self::StagnantResource => f.write_str("stagnant_resource"),
            Self::PairwiseSeparation => f.write_str("pairwise_separation"),
            Self::Tracks => f.write_str("tracks"),
            Self::Response => f.write_str("response"),
            Self::DanglingEntityRef => f.write_str("dangling_entity_ref"),
        }
    }
}

/// Comparison operators with ONE semantics everywhere.
/// Wire format: `lt`, `le`, `gt`, `ge`, `equals`, `ne` (plus the legacy
/// aliases `below` = `le`, `above` = `ge`, `eq` = `equals`; all inclusive
/// boundaries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckOp {
    Lt,
    #[serde(alias = "below")]
    Le,
    Gt,
    #[serde(alias = "above")]
    Ge,
    #[serde(alias = "eq")]
    Equals,
    Ne,
}

/// A reflected numeric leaf: integers stay integers so equality is
/// exact beyond f64's 2^53 integer-representation range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum NumericValue {
    Int(i128),
    Float(f64),
}

impl NumericValue {
    pub(crate) fn as_f64(self) -> f64 {
        match self {
            Self::Int(v) => v as f64,
            Self::Float(v) => v,
        }
    }

    pub(crate) fn is_finite(self) -> bool {
        match self {
            Self::Int(_) => true,
            Self::Float(v) => v.is_finite(),
        }
    }
}

const EQUALITY_REL_TOLERANCE: f64 = 1e-9;
const EQUALITY_ABS_TOLERANCE: f64 = 1e-9;

/// Finite floating-point values compare within an explicit
/// relative/absolute tolerance. Non-finite values use exact equality:
/// NaN equals nothing, and an infinity never equals a finite value.
fn float_eq(a: f64, b: f64) -> bool {
    if !a.is_finite() || !b.is_finite() {
        return a == b;
    }
    (a - b).abs() <= EQUALITY_ABS_TOLERANCE.max(EQUALITY_REL_TOLERANCE * a.abs().max(b.abs()))
}

/// Exact ordering between an integer and an f64, without converting the
/// integer through f64 (which rounds above 2^53). Returns `None` only
/// for NaN (unordered).
fn int_float_cmp(a: i128, b: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    if b.is_nan() {
        return None;
    }
    if b == f64::INFINITY {
        return Some(Ordering::Less);
    }
    if b == f64::NEG_INFINITY {
        return Some(Ordering::Greater);
    }
    // 2^127: every i128 is strictly below +2^127 and at/above -2^127.
    const I128_BOUND_AS_F64: f64 = 170141183460469231731687303715884105728.0;
    if b >= I128_BOUND_AS_F64 {
        return Some(Ordering::Less);
    }
    if b < -I128_BOUND_AS_F64 {
        return Some(Ordering::Greater);
    }
    let trunc = b.trunc() as i128;
    if b.fract() > 0.0 {
        Some(if a <= trunc {
            Ordering::Less
        } else {
            Ordering::Greater
        })
    } else if b.fract() < 0.0 {
        Some(if a >= trunc {
            Ordering::Greater
        } else {
            Ordering::Less
        })
    } else {
        Some(a.cmp(&trunc))
    }
}

impl CheckOp {
    /// Single source of truth for floating-point numeric comparison.
    pub fn holds(self, cur: f64, thr: f64) -> bool {
        match self {
            Self::Lt => cur < thr,
            Self::Le => cur <= thr,
            Self::Gt => cur > thr,
            Self::Ge => cur >= thr,
            Self::Equals => float_eq(cur, thr),
            Self::Ne => !float_eq(cur, thr),
        }
    }

    fn holds_ordering(self, ord: Option<std::cmp::Ordering>) -> bool {
        use std::cmp::Ordering;
        match self {
            Self::Lt => ord == Some(Ordering::Less),
            Self::Le => matches!(ord, Some(Ordering::Less | Ordering::Equal)),
            Self::Gt => ord == Some(Ordering::Greater),
            Self::Ge => matches!(ord, Some(Ordering::Greater | Ordering::Equal)),
            Self::Equals => ord == Some(Ordering::Equal),
            Self::Ne => ord != Some(Ordering::Equal),
        }
    }

    /// Integer-to-integer and mixed integer/float comparisons are exact:
    /// no tolerance crosses the type boundary, so an integer leaf cannot
    /// compare equal to a nearby float (including above 2^53). Float-to-
    /// float leaves use [`Self::holds`].
    pub(crate) fn holds_numeric(self, cur: NumericValue, thr: NumericValue) -> bool {
        match (cur, thr) {
            (NumericValue::Int(a), NumericValue::Int(b)) => self.holds_ordering(Some(a.cmp(&b))),
            (NumericValue::Int(a), NumericValue::Float(b)) => {
                self.holds_ordering(int_float_cmp(a, b))
            }
            (NumericValue::Float(a), NumericValue::Int(b)) => {
                self.holds_ordering(int_float_cmp(b, a).map(std::cmp::Ordering::reverse))
            }
            (NumericValue::Float(a), NumericValue::Float(b)) => self.holds(a, b),
        }
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Equals => "==",
            Self::Ne => "!=",
        }
    }
}

impl std::fmt::Display for CheckOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.symbol())
    }
}

/// Top-level outcome of a playtest run.
///
/// The wire format is externally tagged (`"pass"` for the unit variant,
/// `{"game_failure": {...}}` etc. for the structured variants). The
/// precedence used when several signals are present is
/// `ConfigRejected > Crash > Inconclusive > GameFailure > Pass`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestStatus {
    Pass,
    GameFailure {
        first_unmet: Option<String>,
        tick: Option<u64>,
        observed: Option<String>,
        last_input: Option<String>,
    },
    Crash {
        phase: String,
        message: Option<String>,
        location: Option<String>,
    },
    ConfigRejected {
        errors: Vec<String>,
    },
    Inconclusive {
        reason: String,
    },
}

impl PlaytestStatus {
    pub fn is_pass(&self) -> bool {
        matches!(self, Self::Pass)
    }
    pub fn is_game_failure(&self) -> bool {
        matches!(self, Self::GameFailure { .. })
    }
    pub fn is_crash(&self) -> bool {
        matches!(self, Self::Crash { .. })
    }
    pub fn is_config_rejected(&self) -> bool {
        matches!(self, Self::ConfigRejected { .. })
    }
    pub fn is_inconclusive(&self) -> bool {
        matches!(self, Self::Inconclusive { .. })
    }
    /// Exit code contract for the takeover and battery parents.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Pass => 0,
            Self::GameFailure { .. } => 1,
            Self::Crash { .. } => 2,
            Self::ConfigRejected { .. } => 3,
            Self::Inconclusive { .. } => 4,
        }
    }
}

impl std::fmt::Display for PlaytestStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Pass => "pass",
            Self::GameFailure { .. } => "game_failure",
            Self::Crash { .. } => "crash",
            Self::ConfigRejected { .. } => "config_rejected",
            Self::Inconclusive { .. } => "inconclusive",
        };
        f.write_str(s)
    }
}

impl From<PlaytestStatus> for String {
    fn from(s: PlaytestStatus) -> Self {
        s.to_string()
    }
}

/// Target selector for invariants: which entities the rule applies to.
/// Kept as an enum for wire-format forward compatibility.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetSelector {
    /// Apply to all entities with a Transform component (zero-annotation
    /// path: no bevy_playtest-specific code in the game needed).
    #[default]
    All,
    /// Apply to every entity that has the component named by `name`,
    /// resolved against the GAME's own `TypeRegistry` at run time
    /// (engine components included — e.g. `Camera3d` selects the player
    /// camera without any game-side annotation). The name may be a
    /// registered type path (e.g. `bevy_camera::camera::Camera3d`) or
    /// a short path (final segment, e.g. `Camera3d`) when it is
    /// unambiguous; an ambiguous short name rejects at load because a
    /// silent pick would check a different component than the author
    /// intended.
    WithComponent {
        /// Registered component type name.
        name: String,
    },
    /// Apply to every entity that has ANY of the components named
    /// in `names` — the marker-UNION form: each name resolves through
    /// the same full-path /
    /// unambiguous-short-path walk as `with_component`, and the
    /// selected set is the UNION of the resolved archetype sets.
    /// Loud-failure doctrine (union-or-nothing): an empty list
    /// rejects at validation; any name that fails to resolve —
    /// unknown, or an ambiguous short name — rejects the WHOLE
    /// scenario at load naming the offender, because silently
    /// dropping it would check a different population than the
    /// author intended. Rule features that resolve a path or
    /// variant against the selector's component (watch_path,
    /// leaf_where, variant_any) demand it resolve on EVERY named
    /// component, same union-or-nothing rejection.
    WithComponentAny {
        /// Registered component type names (len >= 1, validated).
        names: Vec<String>,
    },
}

impl TargetSelector {
    /// The component names this selector scopes by, in authored
    /// order — `Some(&[name])` for `WithComponent`, `Some(names)`
    /// for `WithComponentAny`, `None` for `All`. THE single
    /// semantic point for name-based handling: every `matches!`/
    /// `if let` gate that branches on "is this selector
    /// component-scoped?" routes through here, so a future variant
    /// cannot silently fork the bookkeeping lifecycle the way a
    /// `matches!` on one variant would (the four nodes_in_bounds
    /// lifecycle gates — driver WatchedInvariants init, the
    /// recorder filter, the audit tier test, held's routing — are
    /// the house case study: each was invisible to exhaustiveness
    /// checking until routed through this accessor).
    pub fn component_names(&self) -> Option<&[String]> {
        match self {
            Self::All => None,
            Self::WithComponent { name } => Some(std::slice::from_ref(name)),
            Self::WithComponentAny { names } => Some(names),
        }
    }

    /// Deterministic rendering for reports and error strings:
    /// the authored name(s), joined with `|` for unions — never
    /// the "?"/"all" fallback (a `?` leaf on a component-scoped
    /// rule is disclosure degradation).
    pub fn render(&self) -> String {
        match self.component_names() {
            None => "all".to_string(),
            Some([one]) => one.clone(),
            Some(many) => many.join("|"),
        }
    }
}

/// Spatial read-frame qualifier for `pairwise_separation`
/// (judgement layer, composed-space family): which transform the
/// enumeration reads per selected entity. The polarity-like
/// default question answers itself: `local` preserves every
/// existing pin byte-for-byte (additive safety: root-scoped
/// selectors need no migration), while `global` reads the composed
/// `GlobalTransform` —
/// the tier parented games need, because two bodies riding
/// different parents into the same WORLD spot are invisible to a
/// local read (their locals differ), and the reciprocal hole
/// flags coincident locals under differently-posed parents whose
/// worlds are 10 units apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpatialFrame {
    /// Judge pairs in each entity's LOCAL frame (the historical
    /// behavior): read `Transform.translation()`. Correct for
    /// root-level bodies; meaningless-for-parented ones.
    Local,
    /// Judge pairs in WORLD space: read
    /// `GlobalTransform.translation()` — the composed position
    /// after parent-chain propagation. Bodies lacking a
    /// `GlobalTransform` are "not checkable" (the bounds-recorder
    /// doctrine: carrying the marker but no transform of the
    /// declared frame is an authoring gap, not a game defect).
    Global,
}

impl std::fmt::Display for SpatialFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local => f.write_str("local"),
            Self::Global => f.write_str("global"),
        }
    }
}

#[cfg(test)]
mod check_op_tests {
    use super::{CheckOp, NumericValue};

    #[test]
    fn integer_equality_is_exact() {
        let observed = NumericValue::Int(1_000_000_001);
        let expected = NumericValue::Int(1_000_000_000);
        assert!(!CheckOp::Equals.holds_numeric(observed, expected));
        assert!(CheckOp::Ne.holds_numeric(observed, expected));
        assert!(!CheckOp::Equals.holds_numeric(
            NumericValue::Int(10_000_000_005),
            NumericValue::Int(10_000_000_000)
        ));
    }

    #[test]
    fn non_finite_floats_do_not_tolerantly_compare_equal() {
        assert!(!CheckOp::Equals.holds(f64::INFINITY, 42.0));
        assert!(!CheckOp::Equals.holds(f64::NEG_INFINITY, 42.0));
        assert!(!CheckOp::Equals.holds(f64::NAN, f64::NAN));
        assert!(CheckOp::Equals.holds(f64::INFINITY, f64::INFINITY));
        assert!(CheckOp::Ne.holds(f64::NAN, -250.0));
    }

    #[test]
    fn mixed_integer_float_comparisons_are_exact() {
        let billion_plus_one = NumericValue::Int(1_000_000_001);
        let billion_float = NumericValue::Float(1_000_000_000.0);
        assert!(!CheckOp::Equals.holds_numeric(billion_plus_one, billion_float));
        assert!(CheckOp::Ne.holds_numeric(billion_plus_one, billion_float));
        assert!(CheckOp::Gt.holds_numeric(billion_plus_one, billion_float));
        assert!(!CheckOp::Equals.holds_numeric(billion_float, billion_plus_one));
        assert!(CheckOp::Lt.holds_numeric(billion_float, billion_plus_one));
        assert!(CheckOp::Equals.holds_numeric(NumericValue::Int(1_000_000_000), billion_float));

        let above_2_53 = NumericValue::Int(9_007_199_254_740_993);
        let rounded_float = NumericValue::Float(9_007_199_254_740_992.0);
        assert!(!CheckOp::Equals.holds_numeric(above_2_53, rounded_float));
        assert!(CheckOp::Gt.holds_numeric(above_2_53, rounded_float));

        assert!(CheckOp::Lt.holds_numeric(NumericValue::Int(1), NumericValue::Float(1.5)));
        assert!(CheckOp::Ne.holds_numeric(NumericValue::Int(0), NumericValue::Float(f64::NAN)));
        assert!(CheckOp::Lt.holds_numeric(NumericValue::Int(0), NumericValue::Float(f64::INFINITY)));
    }
}

#[cfg(test)]
mod status_tests {
    use super::PlaytestStatus;

    #[test]
    fn outcome_exit_codes_and_wire_shape() {
        let cases = [
            (PlaytestStatus::Pass, 0, serde_json::json!("pass")),
            (
                PlaytestStatus::GameFailure {
                    first_unmet: Some("bounds @ world".into()),
                    tick: Some(4),
                    observed: Some("out of bounds".into()),
                    last_input: Some("scripted key W @ frame 3".into()),
                },
                1,
                serde_json::json!({"game_failure": {
                    "first_unmet": "bounds @ world",
                    "tick": 4,
                    "observed": "out of bounds",
                    "last_input": "scripted key W @ frame 3"
                }}),
            ),
            (
                PlaytestStatus::Crash {
                    phase: "run".into(),
                    message: Some("boom".into()),
                    location: None,
                },
                2,
                serde_json::json!({"crash": {
                    "phase": "run", "message": "boom", "location": null
                }}),
            ),
            (
                PlaytestStatus::ConfigRejected {
                    errors: vec!["bad".into()],
                },
                3,
                serde_json::json!({"config_rejected": {"errors": ["bad"]}}),
            ),
            (
                PlaytestStatus::Inconclusive {
                    reason: "missing readiness".into(),
                },
                4,
                serde_json::json!({"inconclusive": {"reason": "missing readiness"}}),
            ),
        ];
        for (status, code, wire) in cases {
            assert_eq!(status.exit_code(), code);
            assert_eq!(serde_json::to_value(&status).unwrap(), wire);
            let back: PlaytestStatus = serde_json::from_value(wire).unwrap();
            assert_eq!(back, status);
        }
    }
}
