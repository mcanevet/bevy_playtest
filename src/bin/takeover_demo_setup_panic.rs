//! Setup-phase panic child for panic-hook suppression regressions: the
//! active run is acquired before plugin finish/cleanup, and this
//! plugin panics in `finish()`. The driver catches it and writes a
//! `Crash { phase: "setup" }` report; its panic text also reaches stderr
//! via the takeover outcome block.
#[cfg(feature = "takeover")]
fn main() {
    use bevy_app::prelude::*;
    use bevy_playtest::PlaytestPlugin;

    struct FinishPanic;

    impl Plugin for FinishPanic {
        fn build(&self, _app: &mut App) {}
        fn finish(&self, _app: &mut App) {
            panic!(
                "setup finish bomb: Unable to find a GPU! Make sure you have installed required drivers!"
            );
        }
    }

    let mut app = App::new();
    app.add_plugins(PlaytestPlugin);
    app.add_plugins(FinishPanic);
    app.run();
}
