//! Panic-before-takeover-setup child: panics during plugin build, before
//! the runner takes over, so no report can be written. Its panic text must
//! still reach stderr for diagnosis (including the battery's GPU-panic
//! parser).
#[cfg(feature = "takeover")]
fn main() {
    use bevy_app::prelude::*;
    use bevy_playtest::PlaytestPlugin;

    struct BuildPanic;

    impl Plugin for BuildPanic {
        fn build(&self, _app: &mut App) {
            panic!(
                "build bomb before takeover: Unable to find a GPU! Make sure you have installed required drivers!"
            );
        }
    }

    let mut app = App::new();
    app.add_plugins(PlaytestPlugin);
    app.add_plugins(BuildPanic);
    app.run();
}
