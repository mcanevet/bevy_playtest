//! Setup-phase panic child for panic-hook suppression regressions: the
//! active run is acquired before plugin finish/cleanup, and this
//! plugin panics in `finish()` so the panic unwinds out of
//! `run_scenario` with no report. Its panic text must still reach
//! stderr for diagnosis (including the battery's GPU-panic parser).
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
