//! Demo child that logs an ERROR during the settle prelude and marks
//! readiness. Used by the prelude-ERROR expected-findings regression.

#[cfg(feature = "takeover")]
fn main() {
    use bevy_app::prelude::*;
    use bevy_ecs::prelude::*;
    use bevy_playtest::scenario::PlaytestSettleReady;
    use bevy_playtest::PlaytestPlugin;
    use bevy_transform::prelude::*;

    let mut app = App::new();
    app.add_plugins(PlaytestPlugin);
    app.add_systems(Startup, |world: &mut World| {
        tracing::error!(boot_code = 5);
        world.spawn(Transform::from_xyz(1.0, 2.0, 0.0));
        PlaytestSettleReady::mark_ready(world);
    });
    app.add_systems(Update, |mut q: Query<&mut Transform>| {
        for mut t in q.iter_mut() {
            t.translation.x += 0.1;
        }
    });
    app.run();
}
