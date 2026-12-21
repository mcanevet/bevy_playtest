//! Demo "game" for the takeover-child ReplayPass twin (issue #299):
//! asserts its OWN replay-pass label BEFORE the first update, writes
//! the observation to a file, then lets the run proceed normally.
//!
//! Pass B runs as the verification child of `verify_replay`; the test
//! reads the observation file and asserts the child saw
//! `ReplayPass(Pass::B)` — i.e. the label was derived from
//! `BEVY_PLAYTEST_REPLAY_PASS_B_SERIES` BEFORE any pass code ran
//! (pre-fix, the child labeled itself A because the env was read
//! after running pass-A code).
//!
//! The observation records the tick at which the label was read: a
//! Startup-phase read (tick 0, pre-first-update in the settle sense)
//! plus `before_first_update: true` asserted against the driver's
//! RunState.frame at observation time.
fn main() {
    use bevy_app::prelude::*;
    use bevy_ecs::prelude::*;
    use bevy_playtest::PlaytestPlugin;
    use bevy_transform::prelude::*;

    let obs_path = std::env::var("BEVY_PLAYTEST_PASSB_OBS")
        .expect("twin fixture needs BEVY_PLAYTEST_PASSB_OBS");

    let mut app = App::new();
    app.add_plugins(PlaytestPlugin);
    // The observation runs in Startup — BEFORE the first app.update()
    // of the run, and therefore before any recorded frame. If the
    // label were derived after the pass's first update (the old
    // detection timing), this would still observe, but the label
    // would be A on the child — the assert the twin makes.
    app.add_systems(
        Startup,
        move |pass: Option<Res<bevy_playtest::ReplayPass>>,
              state: Option<Res<bevy_playtest::report::__internal::RunState>>| {
            let observed = match (&pass, &state) {
                (Some(p), Some(s)) => {
                    format!("pass={:?} before_first_update={}", p.0, s.frame == 0)
                }
                (p, s) => format!(
                    "MISSING pass={:?} state={:?}",
                    p.as_deref().map(|x| x.0),
                    s.as_deref().map(|x| x.frame)
                ),
            };
            std::fs::write(&obs_path, observed).expect("write observation");
        },
    );
    // A moving entity keeps the run observable (census/frozen hygiene).
    app.add_systems(Startup, |mut commands: Commands| {
        commands.spawn(Transform::from_xyz(1.0, 2.0, 0.0));
    });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.1;
        }
    });
    app.run();
}
