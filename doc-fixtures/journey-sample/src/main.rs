//! Compile check for the game-side snippets in
//! `docs/how-to/write-a-journey.md`. Build it twice from CI:
//! without `playtest` (optional dependency inert) and with `playtest`.

use bevy::prelude::*;

#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct PlaytestProgress {
    stage: u8,
}

#[derive(Component)]
struct Actor;

#[derive(Resource, Default)]
struct Motion {
    baseline: Option<Vec3>,
}

fn register(app: &mut App) {
    app.register_type::<PlaytestProgress>()
        .init_resource::<PlaytestProgress>();
    #[cfg(feature = "playtest")]
    app.init_resource::<bevy_playtest::report::InputConsumptionWitness>();
}

fn move_actor(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut actors: Query<&mut Transform, With<Actor>>,
    mut progress: ResMut<PlaytestProgress>,
    mut motion: ResMut<Motion>,
    #[cfg(feature = "playtest")] mut consumption: Option<
        ResMut<bevy_playtest::report::InputConsumptionWitness>,
    >,
) {
    let Ok(mut transform) = actors.single_mut() else {
        return;
    };
    if !keys.pressed(KeyCode::KeyD) {
        return;
    }
    #[cfg(feature = "playtest")]
    if let Some(witness) = consumption.as_deref_mut() {
        witness.consume("KeyD"); // inside the system that consumes it
    }
    let baseline = *motion.baseline.get_or_insert(transform.translation);
    transform.translation.x += 4.0 * time.delta_secs();
    if progress.stage == 1 && transform.translation.distance(baseline) > 0.25 {
        progress.stage = 2;
    }
}

fn main() {
    let mut app = App::new();
    register(&mut app);
    app.init_resource::<Motion>();
    app.add_systems(Update, move_actor);
}
