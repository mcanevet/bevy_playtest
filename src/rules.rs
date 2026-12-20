//! Rule-name registry: all oracle rule names as an enum.
//!
//! Every entry must be emitted by an oracle that exists in this crate,
//! or be reserved for the scenario_error path. Kept as a single declarative
//! list (enum + ALL + name()) so registries cannot drift.

/// Single source of truth: declares the `Rule` enum, the `Rule::ALL`
/// registry slice, and the snake_case `name()` mapping from one list.
macro_rules! declare_rules {
    ($( $(#[$attr:meta])* $variant:ident => $name:literal ),* $(,)?) => {
        /// All oracle rule names as an enum. Ordered by report name (the
        /// order findings sort in), serialized as that name.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Rule {
            $($(#[$attr])* $variant),*
        }

        impl Rule {
            /// All registered rules (derived from the same list as the
            /// enum itself — cannot drift).
            pub const ALL: &[Rule] = &[$($(#[$attr])* Rule::$variant),*];

            /// The string name used in reports (snake_case).
            pub fn name(self) -> &'static str {
                match self {
                    $($(#[$attr])* Rule::$variant => $name),*
                }
            }

            /// Look up a rule by its report name (inverse of `name`).
            pub fn from_name(name: &str) -> Option<Rule> {
                $($(#[$attr])* if name == $name { return Some(Rule::$variant); })*
                None
            }
        }

        impl std::fmt::Display for Rule {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.name())
            }
        }
    };
}

impl PartialOrd for Rule {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// By report name, as findings sorted when rules were strings.
impl Ord for Rule {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.name().cmp(other.name())
    }
}

impl Rule {
    /// The report name, as `&str` (same as [`Rule::name`]).
    pub fn as_str(self) -> &'static str {
        self.name()
    }
}

impl serde::Serialize for Rule {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// The rule of a finding in a report: a [`Rule`] this build knows, or a
/// name it does not. Findings are always reported under a [`Rule`]; the
/// `Unknown` case only comes from reading a report written by another
/// build (a newer bevy_playtest, or one with other cargo features, whose
/// rules this build does not have), so reading never fails on a rule
/// name and the finding is kept. Ordered by name, serialized as the name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FindingRule {
    Known(Rule),
    Unknown(String),
}

impl FindingRule {
    /// The report name.
    pub fn name(&self) -> &str {
        match self {
            FindingRule::Known(rule) => rule.name(),
            FindingRule::Unknown(name) => name,
        }
    }

    /// The report name (same as [`FindingRule::name`]).
    pub fn as_str(&self) -> &str {
        self.name()
    }

    /// The rule, when this build knows it.
    pub fn known(&self) -> Option<Rule> {
        match self {
            FindingRule::Known(rule) => Some(*rule),
            FindingRule::Unknown(_) => None,
        }
    }
}

impl From<Rule> for FindingRule {
    fn from(rule: Rule) -> Self {
        FindingRule::Known(rule)
    }
}

/// `oracle_error`: a placeholder for building test entries with
/// `..Default::default()`, never emitted that way.
impl Default for FindingRule {
    fn default() -> Self {
        FindingRule::Known(Rule::OracleError)
    }
}

impl PartialOrd for FindingRule {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FindingRule {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.name().cmp(other.name())
    }
}

impl std::fmt::Display for FindingRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl PartialEq<Rule> for FindingRule {
    fn eq(&self, other: &Rule) -> bool {
        self.known() == Some(*other)
    }
}

/// Lets string comparisons (`entry.rule == "frozen_world"`) keep working.
impl PartialEq<str> for FindingRule {
    fn eq(&self, other: &str) -> bool {
        self.name() == other
    }
}

impl PartialEq<&str> for FindingRule {
    fn eq(&self, other: &&str) -> bool {
        self.name() == *other
    }
}

impl PartialEq<String> for FindingRule {
    fn eq(&self, other: &String) -> bool {
        self.name() == other.as_str()
    }
}

impl serde::Serialize for FindingRule {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> serde::Deserialize<'de> for FindingRule {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(match Rule::from_name(&name) {
            Some(rule) => FindingRule::Known(rule),
            None => FindingRule::Unknown(name),
        })
    }
}

impl Rule {
    /// One-line meaning (what invariant of a healthy game this rule
    /// protects).
    pub fn meaning(self) -> &'static str {
        match self {
            Self::FrozenWorld => "Entities must keep changing: a world that stops updating while the game is running is a soft-lock.",
            Self::FrozenWorldIdle => "A visually-silent world while the explorer still has untried surface candidates, recent input reactions, or active probes after exhausting the first pass (for at most twice the grace window): the game is waiting for input, not soft-locked. Advisory: informational by default, escalate with scenario strict_warnings. Once every candidate has been tried, none reacted recently, and either the explorer has stopped probing or the bounded probing grace expires, the gating frozen_world rule applies.",
            Self::Panic => "A system panicked during the run (caught by the panic hook).",
            Self::SystemError => "A Bevy ECS system returned an error that reached the app's error handler (`BevyError` with `ErrorContext::System`). The harness wraps the handler to record the failing system name and error, then delegates to the original handler unchanged; gating like `panic`/`log_error`, with one aggregated finding per system and normalized error message.",
            Self::LogError => "Game code logged at error level.",
            Self::LogWarn => "Game code logged at warn level; informational by default, escalate with scenario strict_warnings.",
            Self::LogCaptureLost => "Log capture was OFF for this process (another tracing subscriber, typically DefaultPlugins' LogPlugin, installed first): log_error/log_warn findings are under-reported for every run in this process.",
            Self::LogBridgeLost => "The log→tracing bridge could not be installed (another `log` crate logger already set): events emitted through `log` — bevy's B000x hierarchy validators, wgpu/naga, any log-crate user — are invisible to log_error/log_warn for every run in this process.",
            Self::LogLevelTampered => "The `log` crate's max level was lowered mid-run while the harness bridge owned the logger (a foreign `set_max_level`): log_error/log_warn findings are under-reported for the affected ticks. A one-time lowering is repaired within one tick by the harness's re-assert; a persistent one means game code re-blinds every tick.",
            Self::NodesInBounds => "Entity positions stay inside declared play-space bounds.",
            Self::ComponentCheck => "An authored-intent check: a numeric field on a reflected component must satisfy the declared comparison across the selected entities (always, or eventually within a deadline).",
            Self::ResourceCheck => "An authored-intent check: a numeric field on a reflected resource must satisfy the declared comparison (always, or eventually within a deadline) — the resource sibling of component_check: game-wide state like scores, economies and cooldowns.",
            Self::StagnantResource => "Rate-form liveness: a watched numeric leaf on a reflected resource must change at least once per window of game time while a declared driver leaf strictly advances — constant scoreboards on a running clock are livelocks, not gameplay.",
            Self::PairwiseSeparation => "Coincident-bodies spatial oracle: every pair of selected entities (via a with_component selector) must stay at least min_distance apart; violating frames fold into episodes, and only an episode that soaks past window_s (in driver units) becomes a finding — sub-soak overlaps are transient fly-bys, not bugs.",
            Self::Tracks => "Agreement between two things (judgement layer, agreement/relative-frame family, rung 2 — the differential relation): a follower entity's numeric leaf must agree with a leader entity's numeric leaf within `tolerance`, judged per frame; disagreement frames fold into episodes soaked by window_s (driver units), and a catch-up inside the window is a legal fly-by lag, not a bug. The self-pair form — follower and leader the SAME entity, leaves differing — is the pile discriminator's native shape: the composed axis (GlobalTransform) must track the local axis (Transform), so a subtree frozen at identity while its locals advance is an unbounded disagreement. Multi-leader is closest-leader pooling (agreeing with any leader is agreeing); never-resolving either side is gating vacuity.",
            Self::Response => "Armed demand must be serviced (judgement layer, L4 temporal family): when a watched numeric leaf on a reflected resource rises above `arm_above`, it must fall by at least `drop` within window_s of driver advance — demand without service is the livelock a flat pin calls green (the queue that fills and never drains). One finding per unfulfilled arming, signature the worst shortfall; never-armed is green, and the fixture owns the trigger-proof that arming demonstrably happened.",
            Self::DanglingEntityRef => "Lifecycle oracle (judgement layer): every registered reflected game component's Entity fields must point at live entities — a game-owned reference to a despawned entity (the vanished-projectile arrow class) is a state bug the moment it exists, so the sweep is periodic post-update, not transition-driven: the referrer stands still while the world changes around it. Two detection paths, each pinned by its own twin: the engine's own field enumeration (`#[entities]` via map_entities with a RECORDER mapper) and a recursive reflect walk (opaque Entity leaves — Option<Entity>, Vec<Entity>, HashMap values) that sees UNMARKED fields too. Exempt by definition: Entity::PLACEHOLDER (the documented sentinel), engine-owned `bevy::`/`bevy_` types (ChildOf hierarchy state is the engine's bookkeeping), harness `bevy_playtest::` types. Name-only authoring surface: no knobs, no selector, no soak — a dangling ref is not an episode. Zero-taint: the sweep reads reflect clones under &World and keeps ALL bookkeeping outside the world (a Resource would spawn a world entity in bevy 0.20 and shift count_spawned against the digest). Gating; a run that never swept one reflected component instance is vacuous — never a silent pass.",
            Self::FiniteTransforms => "Every entity's Transform holds finite values (no NaN/inf).",
            #[cfg(feature = "render")]
            Self::RenderLiveness => "A structurally live render path: a sim-active run with something to draw should have at least one camera that is enabled and written out; informational — a structural rule, it sees the main-world camera components, never the rendered pixels (a live camera rendering black passes).",
            #[cfg(feature = "screen")]
            Self::CaptureUnfulfilled => "An authored capture request that never landed: the scenario asked for walkthrough evidence and the run ended without it — a silently vanished capture is missing evidence, never a quiet pass. Names the capture tag and the reason it never landed (no camera, ambiguous cameras, renderless app, or request still in flight at run end).",
            #[cfg(feature = "screen")]
            Self::CaptureClearTrap => "A landed capture that is near-uniform and matches the capture camera's effective clear color: almost certainly the render-target-not-rendering trap — the black-screenshot class where the image came back but the scene did not render into it. Strict uniformity-to-clear-color comparison (quantization tolerance included), never luma-based; opted out per-capture with expect_clear.",
            Self::VacuousRun => "Nothing was ever observable: no entities to check and no inputs emitted — the run proves nothing about the game.",
            Self::VacuousInvariant => "An invariant matched zero entities; the check proves nothing until there is something to check.",
            Self::WindowUnelapsed => "A stagnant_resource window (in driver-leaf units) never elapsed: the driver never advanced past the window over the whole run, so the stagnation verdict is unjudgeable for THIS run — lengthen the run, shrink the window, or accept the note. Informational: a driver that legitimately rests (frozen world aside) is correct behavior, not a failure.",
            Self::ReplayDivergence => "Same scenario + seed run twice must produce identical per-frame fingerprints; divergence means hidden nondeterminism (wall clock, unseeded RNG, unordered iteration).",
            Self::SettleDeadline => "The settle prelude (settle_assets: true) never saw the game mark PlaytestSettleReady ready within the settle deadline: the game kept returning from zero-delta settle updates without asserting its world is constituted, and the run ends before recorded frame 0. Gating — a game that never asserts readiness is never replay-verifiable. The deadline is a cooperative wall-clock guard checked between settle updates (a hang inside one update is not preemptible by it); no readiness-hook alternative (asset quiescence heuristics) exists by design.",
            Self::SettleFailed => "The game called PlaytestSettleReady::fail during the settle prelude: the game itself asserts its loading/setup failed, so the settle phase ends with this gating violation naming the game's reason, and the run ends before recorded frame 0.",
            Self::StalledProgress => "A churning world is not a progressing one: the frame loop keeps ticking with no inputs buffered and no observable game-state surface change over a whole window — the world is spinning without doing anything.",
            Self::StalledProgressAdvisory => "Legacy advisory name, kept for reading old reports: a `stalled_progress` window, or an empty progress surface, from a scenario that never declared what progress means (no markers, no include_paths, mode auto, require_surface off). Demoted by the rules audit: no longer emitted — an undeclared scenario is silent — and warn-only by construction, never gating under any escalation knob. Declare markers/include_paths, or set progress.require_surface, to opt into `stalled_progress`/`progress_surface_empty`.",
            Self::ProgressSurfaceEmpty => "No game state was verifiable at all during progress monitoring (no reflected game types and no progress markers/resources in scope); progress cannot be assessed. Demoted by the rules audit: OPT-IN (emitted only for scenarios that declare what progress means — markers, include_paths, mode markers or require_surface), silent otherwise, and warn-only by construction — reported, never gating, under any escalation knob.",
            Self::OracleError => "An oracle itself errored while evaluating (infrastructure failure, not a game bug).",
            Self::ScenarioError => "The scenario itself failed (rejected config) rather than the game misbehaving.",
            Self::ConfigError => "The takeover was rejected before any run: the scenario could not be loaded or validated, or another config error occurred (exit 3). The rejection skeleton report preserves the report-always contract — this artifact is the machine-readable record of why no run happened, so a config rejection is never mistaken for a crash. Never a statement about the game's behavior.",
            Self::LintFinding => "Lint-mode finding: the scenario config failed static validation, or a definite type-resolution error was caught by the lint registry probe (BEVY_PLAYTEST_LINT). Never a statement about a real run's outcome.",
            Self::CursorTeleport => "A scripted click in the legacy teleport form (x/y present) jumped the harness cursor to its authored position, synthesizing a frame delta (raw MouseMotion + CursorMoved) that motion-reader games consume as a player drag. Preserved for compatibility, disclosed loudly: each entry reports the exact jump so a report reader sees what the scenario did. Informational — never gates. The click-in-place form (x/y absent) moves nothing.",
            Self::InputUndelivered => "An injected input press never registered on the engine channel the harness seeds (ButtonInput<KeyCode>/<MouseButton>): the frame after injection, the key/button was neither just_pressed nor pressed. The input went blind between the harness and ButtonInput-reading game code — the classic causes are a missing InputPlugin (or a double registration wiping just_pressed), or game logic consuming and clearing the channel. Informational — never gates: a game reading only raw messages (a chat console) legitimately ignores ButtonInput, so the trace names the channel fact, not a verdict.",
            Self::UnconsumedMessages => "A game-owned Message channel with writer systems but zero reader systems (structural read of every initialized schedule's access sets): dead wiring between systems — the message is written, nothing ever consumes it. Informational: observer-held and exclusive-held consumption is invisible in bevy 0.20, so every blindness withholds the per-channel findings behind an unconsumed_messages_blind memo instead of risking a false accusation.",
            Self::UnconsumedMessagesBlind => "The unconsumed_messages audit found a blindness (observers, exclusive systems, read-all access, uninitialized schedules, or masked names in the build) and withheld its per-channel findings: an observer or &mut World system may read any channel at runtime and bevy 0.20 does not expose their access. The memo names the candidate channels — informational disclosure, never a verdict.",
            Self::RadioGroupSelection => "Radio-group single selection: after the frame settles, a RadioGroup (or sibling radio selection group) must have at most one RadioButton carrying bevy_ui::Checked. A second Checked marker means the app updated the selection without clearing the previous button. Informational initially (never gating); evaluated only under the `takeover` feature (no-op in in-process-only builds where bevy_ui/bevy_ui_widgets are not linked); promotion requires validation on clean fixtures and planted bugs.",
        }
    }

    /// Whether this rule is informational — reported but
    /// never gating the run status. Derived from the enum so the
    /// registry cannot drift.
    pub fn is_informational(self) -> bool {
        match self {
            Self::LogWarn
            | Self::LogCaptureLost
            | Self::LogBridgeLost
            | Self::LogLevelTampered
            | Self::ProgressSurfaceEmpty
            | Self::StalledProgressAdvisory
            | Self::WindowUnelapsed
            | Self::CursorTeleport
            | Self::InputUndelivered
            | Self::UnconsumedMessages
            | Self::UnconsumedMessagesBlind
            | Self::FrozenWorldIdle
            | Self::RadioGroupSelection => true,
            #[cfg(feature = "render")]
            Self::RenderLiveness => true,
            _ => false,
        }
    }
}

declare_rules! {
    // Core oracles (producible, tested)
    FrozenWorld => "frozen_world",
    FrozenWorldIdle => "frozen_world_idle",
    Panic => "panic",
    SystemError => "system_error",
    LogError => "log_error",
    LogWarn => "log_warn",
    LogCaptureLost => "log_capture_lost",
    LogBridgeLost => "log_bridge_lost",
    LogLevelTampered => "log_level_tampered",
    NodesInBounds => "nodes_in_bounds",
    FiniteTransforms => "finite_transforms",
    ComponentCheck => "component_check",
    ResourceCheck => "resource_check",
    StagnantResource => "stagnant_resource",

    // Per-injected-input delivery disclosure (B1, roundtable
    // v0.25, cheap tier per the slice owner's disposition):
    // every injected key/mouse press is checked the frame after
    // injection against the harness-seeded ENGINE channel
    // (ButtonInput<KeyCode> / ButtonInput<MouseButton> just_pressed
    // or pressed). Undelivered presses get one informational
    // finding per CODE so a silently input-blind run — the exact
    // class overmind's two-hour misattribution hunt and its
    // still-standing swallowed-click incident both belong to —
    // says so on the report instead of looking inert.
    InputUndelivered => "input_undelivered",

    // Coincident-bodies spatial oracle (judgement layer, slice 1):
    // pairs selected via with_component, folded into episodes,
    // judged against a window_s soak in driver units.
    PairwiseSeparation => "pairwise_separation",

    // (derived_transform_consistency, forbidden_region,
    // entity_stagnation, eventually_enters, entity_containment:
    // retired by the tier-B rules audit — no scenario-level
    // catch anywhere in the validation campaigns.)


    // Agreement/relative-frame family, rung 2 (judgement
    // layer): the differential relation — a follower
    // entity's leaf must agree with a leader entity's leaf
    // within tolerance. The self-pair form (follower and
    // leader the same entity, leaves differing — composed
    // axis vs local axis) is the pile discriminator's
    // native shape.
    Tracks => "tracks",

    // L4 temporal family (judgement layer, resource-leaf
    // operators) on the stagnant_resource recorder machinery —
    // episode folds, driver-unit windows, gap/retreat/freeze
    // semantics verbatim.
    //
    // response: armed demand must be serviced — a rise
    // above arm_above obliges a fall of at least `drop`
    // within window_s; unfulfilled arming = one finding,
    // never-armed = green (trigger-proof is the fixture's).
    // (growing_since, stays, declared_reset: retired by the
    // tier-B rules audit — no scenario-level catch.)
    Response => "response",

    // (action_effect, eventually_enters_advisory,
    // hierarchy_absent, unjudgeable_parent, spawn_safety:
    // retired by the tier-B rules audit — no scenario-level
    // catch anywhere in the validation campaigns.)


    // Lifecycle oracle (judgement layer, rider G): the
    // dangling-entity-reference sweep. Post-update, every frame,
    // two detection paths over reflect clones (#[entities]
    // map_entities with a RECORDER mapper + the recursive reflect
    // walk), PLACEHOLDER/engine/harness exemptions, ALL
    // bookkeeping driver-loop-local (zero-taint digest twin),
    // gating; never-swept-a-component is gating vacuity.
    DanglingEntityRef => "dangling_entity_ref",

    // (structure_clearance: retired by the tier-B rules audit —
    // no scenario-level catch anywhere in the validation
    // campaigns.)


    // Structural render-path health (informational; render-liveness
    // feature). A visual game with no working camera is soft-broken,
    // but "renders correctly" cannot be judged structurally — see
    // Rule::meaning and docs/how-to/headless-ci-gpu.md. Compiled out
    // entirely when the feature is off (Rule::ALL shrinks with it).
    #[cfg(feature = "render")]
    RenderLiveness => "render_liveness",

    // (screen_liveness: retired by the tier-B rules audit —
    // informational pixel-hash evidence with no campaign catch.)


    // Authored-capture evidence contract (gating; scenario-captures
    // feature, src/discovery/captures.rs). A scenario author's capture
    // request that never landed is a GATING finding: the walkthrough build
    // exists precisely so captures cannot silently vanish — a dropped
    // capture means missing walkthrough evidence, never a quiet pass.
    #[cfg(feature = "screen")]
    CaptureUnfulfilled => "capture_unfulfilled",

    // Clear-color tripwire (gating; scenario-captures feature): a
    // landed capture that is near-uniform and matches the capture
    // camera's effective clear color is almost certainly the
    // render-target-not-rendering trap — the "black screenshot"
    // class the design memo (D5) mandates the engine catch. Strict
    // uniformity-to-clear-color comparison, never luma-based;
    // opted out per-capture with expect_clear.
    #[cfg(feature = "screen")]
    CaptureClearTrap => "capture_clear_trap",

    // Structural dead-wiring audit (rider H, always-on):
    // a game-owned `Message` channel the game WRITES (a system
    // holding the access WRITE bit on the `Messages<T>` wrapper)
    // but nothing READS (no system holds read-WITHOUT-write on
    // it) — dead wiring between systems, the internal analogue
    // of declared-but-dead input bindings. INFORMATIONAL: the
    // structural read is sound, but observer-held and exclusive-
    // held consumption is invisible in bevy 0.20, so every
    // blindness withholds per-channel findings behind one
    // fail-open disclosure memo (unconsumed_messages_blind).
    // Promotion to gating is a later owner ruling on real-game
    // evidence.
    UnconsumedMessages => "unconsumed_messages",

    // The fail-open half of the unconsumed_messages audit: the
    // per-channel findings were WITHHELD because a blindness is
    // present (observers, exclusive systems, read-all access,
    // uninitialized schedules, masked names — see
    // src/discovery/unconsumed_messages.rs), and the memo names
    // the candidate channels so the report reader knows what
    // COULD be dead wiring, never a silent gap. Informational.
    UnconsumedMessagesBlind => "unconsumed_messages_blind",

    // Radio-group single selection (informational, takeover-only): more
    // than one Checked RadioButton in one RadioGroup/sibling group
    // after the frame settles. No-op when bevy_ui is not linked.
    RadioGroupSelection => "radio_group_selection",

    // Vacuity guard: a run where nothing was ever observable.
    VacuousRun => "vacuous_run",

    // Vacuity guard: a single invariant matched zero entities.
    VacuousInvariant => "vacuous_invariant",

    // Post-run elision audit: a stagnant_resource window that never
    // elapsed under the driver's own advance (informational — the
    // 0.14 doctrine that a present-but-frozen driver legitimately
    // passes silently must NOT flip pass->fail).
    WindowUnelapsed => "window_unelapsed",

    // Verification depth.
    ReplayDivergence => "replay_divergence",
    // Settle-prelude gating rules (issue #299, src/settle.rs + driver
    // prelude): the opt-in replay-settle phase fails loudly, never
    // silently. settle_deadline: the game never marked
    // PlaytestSettleReady ready within the wall-clock deadline.
    // settle_failed: the game itself asserted loading failed.
    SettleDeadline => "settle_deadline",
    SettleFailed => "settle_failed",

    // Progress-liveness oracle (progress.rs): a churning-but-dead world.
    StalledProgress => "stalled_progress",
    // The same evidence when the scenario never said what progress
    // means: the oracle cannot tell a stall from a quiet stretch.
    StalledProgressAdvisory => "stalled_progress_advisory",
    ProgressSurfaceEmpty => "progress_surface_empty",

    // Lint mode (plugin.rs): a config-coherence finding surfaced by
    // `BEVY_PLAYTEST_LINT` — an aggregated scenario validation
    // error or a definite resolution error caught by the registry
    // probe of the booted App. The config is wrong, not the game:
    // lint never says anything about a real run's outcome.
    LintFinding => "lint_finding",

    // Infrastructure errors
    OracleError => "oracle_error",
    ScenarioError => "scenario_error",

    // Load/config rejection (plugin.rs): the takeover exited 3 after
    // failing to load or validate the scenario (or another config
    // error) — the rejection skeleton report exists so the
    // report-always contract holds on EVERY exit path. Carried by
    // the report artifact written before the exit, never stderr
    // alone: the battery parent (and any CI reader) must be able to
    // distinguish "config rejected" from "crashed with no report"
    // without parsing prose.
    ConfigError => "config_error",

    // Cursor-teleport disclosure (driver, scripted clicks): a
    // mouse_clicks entry in the LEGACY teleport form (x/y present)
    // jumped the harness cursor to its authored position, and the
    // synthesized frame delta (raw MouseMotion + CursorMoved.delta)
    // reached motion-reader games as if the player dragged. The
    // behavior is preserved for compatibility — but the hazard is
    // disclosed loudly, never silent: every synthesized teleport
    // delta is reported as an informational finding so a report
    // reader sees the exact jumps the scenario performed. The
    // click-in-place form (x/y absent) produces no teleport and no
    // disclosure. Informational by design: existing scenarios depend
    // on the teleport message set, and the disclosure exists to
    // EXPLAIN, not to gate — authors migrate at their leisure (the
    // alternative click_in_place keyword arrives with the O5 grammar
    // slice). Anchor: doom's Round-2 banked incident (pitch-camera
    // corrupting its own compass bearing when a scripted click's
    // compensating motion was summed as a player drag), ratified as
    // blocker B2 in roundtable v0.25 (13/13).
    CursorTeleport => "cursor_teleport",
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut sorted: Vec<&str> = Rule::ALL.iter().map(|r| r.name()).collect();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), Rule::ALL.len(), "Duplicate rule names found");
    }

    #[test]
    fn rule_names_valid_format() {
        for &rule in Rule::ALL {
            let name = rule.name();
            assert!(!name.is_empty(), "Empty rule name");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()),
                "Invalid rule name format: {name}"
            );
        }
    }

    #[test]
    fn every_rule_has_meaning() {
        for &rule in Rule::ALL {
            assert!(!rule.meaning().is_empty(), "{rule} lacks meaning");
        }
    }
}
