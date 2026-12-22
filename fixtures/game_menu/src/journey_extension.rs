//! SYNTHETIC, TEST-ONLY journey extension for the game_menu fixture.
//!
//! This module is compiled unconditionally so the generated fixture keeps
//! working after `scripts/fetch_bevy_examples.sh` regenerates `main.rs`;
//! all behavior is gated behind the `journey_actor` cargo feature (off in
//! the stock fixture). It proves the harness journey contract, not that
//! the stock game_menu demo is playable.

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    #[cfg(feature = "journey_actor")]
    journey_actor::plugin(app);
    #[cfg(not(feature = "journey_actor"))]
    let _ = app;
}

#[cfg(feature = "journey_actor")]
mod journey_actor {
    use super::*;
    use crate::GameState;

    /// Game-owned numeric gameplay witness for the synthetic fixture
    /// journey contract (stage 0/1/2).
    #[derive(Resource, Reflect, Default, Debug)]
    #[reflect(Resource)]
    pub struct PlaytestProgress {
        pub stage: u8,
    }

    #[derive(Component)]
    struct JourneyActor;

    #[derive(Resource, Default)]
    struct JourneyMotion {
        baseline: Option<Vec3>,
    }

    #[cfg(feature = "journey_error")]
    #[derive(Resource, Default)]
    struct JourneyErrorState {
        fired: bool,
    }

    #[cfg(feature = "journey_error")]
    fn emit_unrelated_error(mut state: ResMut<JourneyErrorState>) {
        if !state.fired {
            state.fired = true;
            bevy::log::error!("synthetic journey unrelated error");
        }
    }

    pub fn plugin(app: &mut App) {
        app.register_type::<PlaytestProgress>()
            .init_resource::<PlaytestProgress>()
            .init_resource::<JourneyMotion>()
            .add_systems(OnEnter(GameState::Game), enter_game)
            .add_systems(OnExit(GameState::Game), exit_game)
            .add_systems(
                Update,
                enter_game_on_menu_key.run_if(in_state(GameState::Menu)),
            )
            .add_systems(Update, move_actor.run_if(in_state(GameState::Game)));
        #[cfg(feature = "journey_error")]
        {
            app.init_resource::<JourneyErrorState>();
            app.add_systems(Update, emit_unrelated_error);
        }
        #[cfg(feature = "playtest")]
        app.init_resource::<bevy_playtest::report::InputConsumptionWitness>();
    }

    fn enter_game_on_menu_key(
        keys: Res<ButtonInput<KeyCode>>,
        mut next: ResMut<NextState<GameState>>,
    ) {
        for key in [
            KeyCode::Enter,
            KeyCode::NumpadEnter,
            KeyCode::Space,
            KeyCode::KeyE,
            KeyCode::KeyN,
        ] {
            if keys.just_pressed(key) {
                next.set(GameState::Game);
                break;
            }
        }
    }

    fn enter_game(
        mut commands: Commands,
        mut progress: ResMut<PlaytestProgress>,
        mut motion: ResMut<JourneyMotion>,
    ) {
        commands.spawn((JourneyActor, Transform::from_xyz(0.0, 0.0, 0.0)));
        progress.stage = 1;
        motion.baseline = None;
    }

    fn exit_game(
        mut commands: Commands,
        actors: Query<Entity, With<JourneyActor>>,
        mut progress: ResMut<PlaytestProgress>,
        mut motion: ResMut<JourneyMotion>,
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
        mut actors: Query<&mut Transform, With<JourneyActor>>,
        mut progress: ResMut<PlaytestProgress>,
        mut motion: ResMut<JourneyMotion>,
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
        // Game-side witness: record the tick on which THIS system
        // consumes the movement command (never inferred from ButtonInput).
        #[cfg(feature = "playtest")]
        if let Some(witness) = consumption.as_deref_mut() {
            witness.consume("KeyD");
        }
        let baseline = *motion.baseline.get_or_insert(transform.translation);
        #[cfg(not(feature = "journey_nomove"))]
        {
            transform.translation.x += 4.0 * time.delta_secs();
        }
        #[cfg(feature = "journey_nomove")]
        {
            let _ = &time;
            let _ = &mut transform;
        }
        if progress.stage == 1 && transform.translation.distance(baseline) > 0.25 {
            progress.stage = 2;
        }
    }
}
