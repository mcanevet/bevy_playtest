//! Compile check for the game-side snippets in
//! `docs/how-to/write-a-journey.md`. Build it twice from CI:
//! without `playtest` (optional dependency inert) and with `playtest`.

use bevy::prelude::*;

#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct PlaytestProgress {
    stage: u8,
}

#[derive(States, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
enum GameState {
    #[default]
    Menu,
    Playing,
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

fn enter_play_on_key(keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<GameState>>) {
    if keys.just_pressed(KeyCode::Enter) {
        next.set(GameState::Playing);
    }
}

fn enter_playing(
    mut commands: Commands,
    mut progress: ResMut<PlaytestProgress>,
    mut motion: ResMut<Motion>,
) {
    commands.spawn((Actor, Transform::default()));
    progress.stage = 1;
    motion.baseline = None;
}

fn exit_playing(
    mut commands: Commands,
    actors: Query<Entity, With<Actor>>,
    mut progress: ResMut<PlaytestProgress>,
    mut motion: ResMut<Motion>,
) {
    for entity in &actors {
        commands.entity(entity).despawn();
    }
    progress.stage = 0;
    motion.baseline = None;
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

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<Motion>()
        .init_state::<GameState>()
        .add_systems(OnEnter(GameState::Playing), enter_playing)
        .add_systems(OnExit(GameState::Playing), exit_playing)
        .add_systems(Update, enter_play_on_key.run_if(in_state(GameState::Menu)))
        .add_systems(Update, move_actor.run_if(in_state(GameState::Playing)));
    register(&mut app);
    app
}

fn main() {
    let _app = build_app();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(app: &mut App, state: GameState) {
        app.world_mut()
            .resource_mut::<NextState<GameState>>()
            .set(state);
        app.update();
    }

    #[test]
    fn entry_and_exit_preserve_stage_and_despawn_actor() {
        let mut app = build_app();
        app.update();

        assert_eq!(app.world().resource::<PlaytestProgress>().stage, 0);
        assert_eq!(
            *app.world().resource::<State<GameState>>().get(),
            GameState::Menu
        );
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Actor>>()
                .iter(app.world())
                .count(),
            0
        );

        request(&mut app, GameState::Playing);
        assert_eq!(app.world().resource::<PlaytestProgress>().stage, 1);
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Actor>>()
                .iter(app.world())
                .count(),
            1
        );
        assert!(app.world().resource::<Motion>().baseline.is_none());

        request(&mut app, GameState::Menu);
        assert_eq!(app.world().resource::<PlaytestProgress>().stage, 0);
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Actor>>()
                .iter(app.world())
                .count(),
            0
        );
        assert!(app.world().resource::<Motion>().baseline.is_none());

        request(&mut app, GameState::Playing);
        assert_eq!(app.world().resource::<PlaytestProgress>().stage, 1);
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Actor>>()
                .iter(app.world())
                .count(),
            1
        );
        assert!(app.world().resource::<Motion>().baseline.is_none());
    }
}
