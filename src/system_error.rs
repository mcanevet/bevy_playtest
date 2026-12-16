//! Bevy ECS system-error capture (`system_error`).
//!
//! Bevy 0.20 routes a fallible system's `Err(BevyError)` through the world's
//! fallback error handler (`FallbackErrorHandler`). Before the harness's first
//! frame we replace that function pointer with a wrapper that records the
//! failure (only for `ErrorContext::System`, carrying the system name) and then
//! delegates to the application's original handler, so warn/panic/custom/ignore
//! behavior is preserved exactly.
//!
//! The wrapper is a bare `fn(BevyError, ErrorContext)` (Bevy's `ErrorHandler`
//! type is a function pointer with no closure state), so the original handler
//! lives in a process-global slot. `run_scenario_inner` installs it after the
//! app has finished/cleaned up its plugins (so a handler installed by a
//! plugin's build/finish is the one wrapped) and restores it at run end.
//! Limitation: an application that replaces `FallbackErrorHandler` directly in
//! a world after the harness installs its wrapper, or inserts a brand-new
//! sub-app later, bypasses the wrapper for that world. Only one run is active
//! per process (enforced by the sink run lock), so the global original slot is
//! never shared across concurrent runs.

use bevy_app::App;
use bevy_ecs::error::{
    match_severity, BevyError, ErrorContext, ErrorHandler, FallbackErrorHandler,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

/// Original handler captured for the active run's wrapper to delegate to.
static ORIGINAL: RwLock<ErrorHandler> = RwLock::new(match_severity);

/// Whether this run had to insert a new `FallbackErrorHandler` resource (the
/// app had none). In Bevy 0.20 resources are entities, so that insertion adds
/// one harness-owned entity and archetype; breadth counters subtract it to
/// keep the game-visible counts (and progress/digest goldens) unchanged.
static INSERTED_RESOURCE: AtomicBool = AtomicBool::new(false);

pub(crate) fn inserted_handler_resource() -> usize {
    usize::from(INSERTED_RESOURCE.load(Ordering::Acquire))
}

fn original_handler() -> ErrorHandler {
    *ORIGINAL
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The wrapper installed into every wrapped world's `FallbackErrorHandler`.
fn wrapper(error: BevyError, ctx: ErrorContext) {
    let severity = error.severity();
    if let ErrorContext::System { name, .. } = &ctx {
        let message = error.to_string().trim_end().to_string();
        crate::sinks::record_system_error(
            name.to_string(),
            severity_name(severity).to_string(),
            message,
        );
    }
    // Call the application's original handler unchanged. It may log, ignore,
    // return, or panic with the original payload; take no locks across it.
    original_handler()(error, ctx);
}

fn severity_name(severity: bevy_ecs::error::Severity) -> &'static str {
    use bevy_ecs::error::Severity;
    match severity {
        Severity::Ignore => "Ignore",
        Severity::Trace => "Trace",
        Severity::Debug => "Debug",
        Severity::Info => "Info",
        Severity::Warning => "Warning",
        Severity::Error => "Error",
        Severity::Panic => "Panic",
    }
}

fn same_handler(a: ErrorHandler, b: ErrorHandler) -> bool {
    std::ptr::fn_addr_eq(a, b)
}

/// Wrap the effective fallback error handler of the app (and any existing
/// sub-app sharing it), returning the original handler for [`restore`].
pub(crate) fn install(app: &mut App) -> ErrorHandler {
    let main_handler = app.world().fallback_error_handler();
    let already_wrapper = same_handler(main_handler, wrapper);
    INSERTED_RESOURCE.store(
        !already_wrapper && !app.world().contains_resource::<FallbackErrorHandler>(),
        Ordering::Release,
    );
    let original = if already_wrapper {
        // Re-install over an unrestored wrapper (e.g. a previous setup panic):
        // keep the real original rather than wrapping ourselves recursively.
        original_handler()
    } else {
        main_handler
    };
    *ORIGINAL
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = original;
    for sub_app in app.sub_apps_mut().iter_mut() {
        let existing = sub_app.world().fallback_error_handler();
        // Preserve distinct sub-app handlers untouched: only wrap worlds that
        // were using the same handler as the main world (or our own wrapper).
        if same_handler(existing, original) || same_handler(existing, wrapper) {
            sub_app
                .world_mut()
                .insert_resource(FallbackErrorHandler(wrapper));
        }
    }
    original
}

/// Put the original handler back so the app behaves unchanged after the run.
pub(crate) fn restore(app: &mut App, original: ErrorHandler) {
    INSERTED_RESOURCE.store(false, Ordering::Release);
    for sub_app in app.sub_apps_mut().iter_mut() {
        let existing = sub_app.world().fallback_error_handler();
        if !same_handler(existing, wrapper) {
            continue;
        }
        if same_handler(original, match_severity) {
            // If the app had no explicit resource, leave it absent again so a
            // later `App::set_error_handler` still works as Bevy documents.
            sub_app
                .world_mut()
                .remove_resource::<FallbackErrorHandler>();
        } else {
            sub_app
                .world_mut()
                .insert_resource(FallbackErrorHandler(original));
        }
    }
}
