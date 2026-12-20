//! Demon-stack fixture game (planted spatial defect).
//!
//! A minimal deterministic arena: six demons converge on a
//! stationary player and pile into a sustained contact spiral —
//! the arena-shooter defect whose real-game shape (a six-enemy
//! contact-damage stack) the `pairwise_separation` rule
//! was built to judge. This fixture is the rule's fixture-tier
//! LITMUS: the pile is the planted truth, and the golden-verdict
//! test in `tests/playtest.rs` pins the rule catching it RED —
//! one episode, worst pair, bounded roster — plus the fly-by
//! control that must stay silent.
//!
//! Design constraints (mirrors the known_answer doctrine):
//! - Deterministic: no wall clock, no RNG, frame-driven only.
//! - The planted defect is VISIBLE to the judgement layer by
//!   construction: `Demon` is `Reflect`-derived and registered, so
//!   a `pairwise_separation` selector can name it.
//! - Movement keeps every transform genuinely changing (the pile
//!   chases a jittering target) — a frozen pile would trip
//!   `frozen_world`, which is ANOTHER oracle's story, and the
//!   litmus pins exactly the pairwise finding.
//!
//! IMPORTANT (do not "fix" silently): the spiral convergence in
//! `demon_dynamics` has NO separation term. A collision-resolution
//! pass would erase the planted defect this fixture exists to
//! exhibit; the pairwise rule must be able to go red against it.
//!
//! Two further deterministic mechanics ride along as ORACLE-GAP
//! replicas for the held-out planted-bug campaign's misses
//! (docs/validation/planted-bugs.md): the beat/aura pair replicates
//! atelier-chess' `inverted_motion_blend_target` (a `tracks`
//! scenario judges the follower), and the solve-ledger pair
//! replicates sokoban-rs' `level_solved_event_never_written` (a
//! `response` scenario judges the drained demand). Both plants are
//! runtime-mutable (`DEMON_STACK_MUTATION`, see `Mutation`) and
//! planted statically for the benchmark (`benchmark/patches/
//! demon_stack/`), each with RED/GREEN golden tests in
//! `tests/playtest.rs`. They leave the pile untouched — the
//! pairwise litmus verdict pins exactly one finding, still.

use bevy::prelude::*;

/// Marker for the selector: `#[derive(Reflect)]` + `register_type`
/// puts the name `Demon` on the game's reflection surface so an
/// authored `pairwise_separation` invariant can target it.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Demon;

/// Player marker — the pile target. Stationary but breathing, so
/// the world never looks frozen to the liveness oracles.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Player;

/// Shared chase target for the pile: recomputed deterministically
/// from the frame counter every frame (no wall clock, no RNG) and
/// WRITTEN into this registered resource, so the run's state digest
/// sees a reflected game resource genuinely evolving — the eval
/// tier's state trace can measure it. Demons steer toward it with
/// proportional velocity, so six bodies converge from their spawn
/// ring into a shrinking spiral that ends in near-perfect
/// coincidence around the player — a sustained overlap, not a
/// fly-by.
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct PileTarget {
    x: f32,
    z: f32,
}

/// Frame counter driving the deterministic jitter.
#[derive(Resource, Default)]
struct Frame(u32);

/// Fixture-owned mutation selector (mirrors the known_answer
/// `KNOWN_ANSWER_MUTATION` doctrine): `DEMON_STACK_MUTATION` names a
/// runtime code mutation, unset/empty means pristine, any other value
/// panics the game loudly. Deliberately NOT `BEVY_PLAYTEST_`-prefixed
/// — the takeover rejects and the battery strips that namespace; this
/// is fixture-owned configuration, not harness configuration. The
/// benchmark plants the same two defects statically via patches
/// (`benchmark/patches/demon_stack/`); the env var exists so the
/// fixture's RED/GREEN golden tests can flip the plants at runtime.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Mutation {
    #[default]
    None,
    /// The ambience motion blend eases toward the WRONG target (0
    /// when motion is engaged) — the atelier-chess
    /// `inverted_motion_blend_target` replica: the aura's bob never
    /// engages and the follower settles completely still while the
    /// leader keeps beating.
    AuraBlendInverted,
    /// The solve-record step never fires — the sokoban-rs
    /// `level_solved_event_never_written` replica: waves complete
    /// (the demand is demonstrably armed) but the record step that
    /// drains the ledger is dropped, so the backlog climbs forever.
    SolveRecordDropped,
}

impl Mutation {
    fn from_env() -> Self {
        match std::env::var("DEMON_STACK_MUTATION").as_deref() {
            Err(_) | Ok("") => Mutation::None,
            Ok("aura_blend_inverted") => Mutation::AuraBlendInverted,
            Ok("solve_record_dropped") => Mutation::SolveRecordDropped,
            Ok(other) => panic!("unknown DEMON_STACK_MUTATION '{other}'"),
        }
    }
}

/// The mutation, inserted as a resource so systems can read it
/// without re-parsing the environment per system.
#[derive(Resource, Clone, Copy, Default)]
struct MutationSetting(Mutation);

/// Leader marker: the ambience BEAT source. `value` is the
/// reflect-path leaf a `tracks` leader names (`leader_path: "value"`).
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Beat {
    value: f32,
}

/// Follower marker: the ambience aura whose bob must TRACK the beat.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Aura;

/// The aura's motion blend: eases toward the motion target each frame
/// (the atelier-chess backdrop's `motion_blend` ease, 3.5/s), scaling
/// how much of the beat the aura follows.
#[derive(Resource, Default)]
struct AuraMotion {
    blend: f32,
}

/// Motion BLEND TARGET (not the amplitude): motion engaged means the
/// blend eases toward 1.0 so the aura follows the beat fully. The
/// planted benchmark patch inverts this constant — the chess
/// inverted_motion bug class (blend eases to 0, motion never engages,
/// the follower settles still).
const MOTION_BLEND_TARGET: f32 = 1.0;

/// Frames between a solve coming due (ledger armed) and the record
/// step draining it. The planted benchmark patch pushes this past
/// every frame — the sokoban dropped-record bug class.
const SOLVE_RECORD_LAG_FRAMES: u32 = 30;

/// Frames between successive waves coming due.
const WAVE_PERIOD_FRAMES: u32 = 90;

/// The solve ledger: every `WAVE_PERIOD_FRAMES` a wave's puzzle
/// completes and the demand is armed (`pending` rises by one); the
/// record step drains it `SOLVE_RECORD_LAG_FRAMES` later. `pending`
/// is the numeric leaf the `response` rule watches.
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct SolveLedger {
    pending: f32,
}

fn setup(mut commands: Commands) {
    // Camera: a real game always has one, and `render_liveness`
    // reports the absence as a standing (informational) finding —
    // without it, the litmus report would carry a second, planted-
    // by-omission finding, breaking the golden verdict's "exactly
    // the pairwise finding and nothing else" claim. The demons are
    // selected by `Demon`, not proximity to a camera, so this
    // changes no pair geometry.
    commands.spawn(Camera3d::default());

    // Player parked at the origin.
    commands.spawn((Player, Transform::from_xyz(0.0, 0.0, 0.0)));

    // Six demons on a spawn ring, radius 8 — the same shape the
    // arena shooter's contact damage produced: every demon heads
    // for the same point, and nothing pushes back.
    for i in 0..6 {
        let angle = i as f32 * std::f32::consts::TAU / 6.0;
        commands.spawn((
            Demon,
            Transform::from_xyz(angle.cos() * 8.0, 0.0, angle.sin() * 8.0),
        ));
    }

    // The ambience pair: a beat beacon (the tracks leader) and the
    // aura that must track it. Parked away from the arena so no
    // spatial oracle can confuse them with the pile.
    commands.spawn((Beat::default(), Transform::from_xyz(0.0, 3.0, 0.0)));
    commands.spawn((Aura, Transform::from_xyz(2.0, 0.0, 0.0)));
}

/// The planted defect: proportional homing with NO separation term.
fn demon_dynamics(
    mut demons: Query<&mut Transform, With<Demon>>,
    mut target: ResMut<PileTarget>,
    frame: Res<Frame>,
) {
    // Deterministic jitter keeps the pile target genuinely moving
    // (liveness) while staying inside a ~0.5 unit box (the pile
    // cannot drift out of coincidence).
    let jx = (frame.0 as f32 * 0.37).sin() * 0.25;
    let jz = (frame.0 as f32 * 0.61).cos() * 0.25;
    target.x = jx;
    target.z = jz;
    for mut t in demons.iter_mut() {
        let dx = target.x - t.translation.x;
        let dz = target.z - t.translation.z;
        // Proportional homing: as distance shrinks, so does the
        // step — the spiral tightens into sustained coincidence
        // rather than an oscillator that orbits the target forever.
        t.translation.x += dx * 0.08;
        t.translation.z += dz * 0.08;
    }
}

/// The breathing player: scale oscillates so the world's transform
/// set keeps changing even at terminal pile density — the pile
/// itself also keeps micro-moving (target jitter), so no phantom
/// -write shape arises.
fn player_breathing(frame: Res<Frame>, mut player: Query<&mut Transform, With<Player>>) {
    if let Ok(mut t) = player.single_mut() {
        let s = 1.0 + (frame.0 as f32 * 0.13).sin() * 0.1;
        t.scale = Vec3::splat(s);
    }
}

/// The beat beacon: a deterministic slow oscillation (period ~10.5 s
/// at tps 60) with a DC offset so |value| never dips near the
/// tracks tolerance — a clean run's blend ramp must be the only
/// sub-soak disagreement, and the inverted-blend defect must never
/// close its episode by coasting through a quiet beat.
fn beat_pulse(frame: Res<Frame>, mut beacons: Query<&mut Beat>) {
    for mut beat in beacons.iter_mut() {
        beat.value = 0.5 * (frame.0 as f32 * 0.01).sin() + 0.3;
    }
}

/// The aura's motion blend: eases toward the motion target each
/// frame with the atelier-chess backdrop's ease shape (3.5/s). The
/// `aura_blend_inverted` mutation (and its benchmark patch) sends the
/// blend to 0 while motion is engaged — the follower settles
/// completely still from frame 0 while the leader keeps beating.
fn aura_motion(mutation: Res<MutationSetting>, time: Res<Time>, mut motion: ResMut<AuraMotion>) {
    let target = if mutation.0 == Mutation::AuraBlendInverted {
        0.0
    } else {
        MOTION_BLEND_TARGET
    };
    let ease = 1.0 - (-time.delta_secs() * 3.5).exp();
    motion.blend += (target - motion.blend) * ease;
    if (motion.blend - target).abs() < 0.001 {
        motion.blend = target;
    }
}

/// The follower: the aura's bob is the blend times the leader's
/// beat — full engagement (blend 1.0) means the follower leaf
/// (`translation.y`) EQUALS the leader leaf (`Beat.value`), the
/// agreement the `tracks` rule judges. A blend stuck at 0 leaves the
/// follower frozen while the leader keeps beating.
fn aura_follows(
    beacons: Query<&Beat>,
    mut auras: Query<&mut Transform, With<Aura>>,
    motion: Res<AuraMotion>,
) {
    if let (Some(beat), Ok(mut t)) = (beacons.iter().next(), auras.single_mut()) {
        t.translation.y = motion.blend * beat.value;
    }
}

/// Wave completion: every `WAVE_PERIOD_FRAMES` a wave's puzzle
/// completes and the demand is armed. This step is NOT the bug
/// surface — the sokoban defect class drops the RECORD step below.
fn wave_solves(frame: Res<Frame>, mut ledger: ResMut<SolveLedger>) {
    if frame.0 > 0 && frame.0 % WAVE_PERIOD_FRAMES == 0 {
        ledger.pending += 1.0;
    }
}

/// The record step: `SOLVE_RECORD_LAG_FRAMES` after a wave came due,
/// the solved wave is recorded and drained (sokoban's
/// `level_solved_events.write_default()` analogue). The
/// `solve_record_dropped` mutation (and its benchmark patch) drops
/// this step: the demand is demonstrably armed — the ledger climbs —
/// but nothing ever services it.
fn record_solves(
    mutation: Res<MutationSetting>,
    frame: Res<Frame>,
    mut ledger: ResMut<SolveLedger>,
) {
    if mutation.0 == Mutation::SolveRecordDropped {
        return;
    }
    if ledger.pending > 0.0 && frame.0 % WAVE_PERIOD_FRAMES == SOLVE_RECORD_LAG_FRAMES {
        ledger.pending -= 1.0;
    }
}

fn tick_frame(mut frame: ResMut<Frame>) {
    frame.0 += 1;
}

fn main() {
    let mutation = Mutation::from_env();
    App::new()
        .add_plugins(default_plugins())
        .add_plugins(playtest_plugins())
        .insert_resource(MutationSetting(mutation))
        .init_resource::<PileTarget>()
        .init_resource::<Frame>()
        .init_resource::<AuraMotion>()
        .init_resource::<SolveLedger>()
        .register_type::<Demon>()
        .register_type::<Player>()
        .register_type::<PileTarget>()
        .register_type::<Beat>()
        .register_type::<Aura>()
        .register_type::<SolveLedger>()
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                demon_dynamics,
                player_breathing,
                beat_pulse,
                aura_motion,
                aura_follows,
                wave_solves,
                record_solves,
                tick_frame,
            )
                .chain(),
        )
        .run();
}

/// Feature-gated plugin pair — mirrors the fetch script's mechanical
/// edit on fetched fixtures: plain builds get stock `DefaultPlugins`
/// (compiling this file with zero bevy_playtest involvement), test
/// builds get the harness plugins so the battery can drive the
/// child process.
#[cfg(feature = "playtest")]
fn default_plugins() -> bevy_playtest::PlaytestDefaultPlugins {
    bevy_playtest::PlaytestDefaultPlugins
}
#[cfg(not(feature = "playtest"))]
fn default_plugins() -> bevy::DefaultPlugins {
    bevy::DefaultPlugins
}

#[cfg(feature = "playtest")]
fn playtest_plugins() -> (bevy_playtest::PlaytestPlugin,) {
    (bevy_playtest::PlaytestPlugin,)
}
#[cfg(not(feature = "playtest"))]
fn playtest_plugins() -> () {}
