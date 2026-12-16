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
//! type is a function pointer with no closure state), so originals live in a
//! fixed slot table: slot 0 is the main world and each existing sub-app gets
//! its own slot, preserving distinct per-app handlers. `run_scenario_inner`
//! installs wrappers after plugins finish/clean up and restores each world's
//! original handler and resource presence at run end, including early returns
//! and unwinds caught around the installed body. Limitation: more than
//! [`WRAPPER_SLOTS`] worlds, or a world that replaces `FallbackErrorHandler`
//! after installation / a brand-new sub-app inserted later, bypasses wrapping
//! for that world. Only one run is active per process (enforced by the sink run
//! lock), so the slot table is never shared across concurrent runs.

use bevy_app::App;
use bevy_ecs::error::{
    match_severity, BevyError, ErrorContext, ErrorHandler, FallbackErrorHandler,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

/// Number of existing worlds (main + sub-apps) we can wrap in one run.
const WRAPPER_SLOTS: usize = 16;

static ORIGINALS: [RwLock<ErrorHandler>; WRAPPER_SLOTS] =
    [const { RwLock::new(match_severity) }; WRAPPER_SLOTS];

/// Whether this run had to insert a new `FallbackErrorHandler` resource into
/// the main world (the app had none). In Bevy 0.20 resources are entities, so
/// that insertion adds one harness-owned entity and archetype; breadth counters
/// subtract it to keep game-visible counts (and progress/digest goldens)
/// unchanged.
static INSERTED_RESOURCE: AtomicBool = AtomicBool::new(false);

pub(crate) fn inserted_handler_resource() -> usize {
    usize::from(INSERTED_RESOURCE.load(Ordering::Acquire))
}

macro_rules! wrapper_fns {
    ($($name:ident => $slot:expr),* $(,)?) => {
        $(
            fn $name(error: BevyError, ctx: ErrorContext) {
                record_and_delegate($slot, error, ctx);
            }
        )*
        const WRAPPERS: [ErrorHandler; WRAPPER_SLOTS] = [$($name),*];
    };
}

wrapper_fns!(
    wrapper_0 => 0,
    wrapper_1 => 1,
    wrapper_2 => 2,
    wrapper_3 => 3,
    wrapper_4 => 4,
    wrapper_5 => 5,
    wrapper_6 => 6,
    wrapper_7 => 7,
    wrapper_8 => 8,
    wrapper_9 => 9,
    wrapper_10 => 10,
    wrapper_11 => 11,
    wrapper_12 => 12,
    wrapper_13 => 13,
    wrapper_14 => 14,
    wrapper_15 => 15,
);

fn record_and_delegate(slot: usize, error: BevyError, ctx: ErrorContext) {
    let severity = error.severity();
    if let ErrorContext::System { name, .. } = &ctx {
        let message = error.to_string().trim_end().to_string();
        crate::sinks::record_system_error(
            name.to_string(),
            severity_name(severity).to_string(),
            message,
        );
    }
    // Call this world's original handler unchanged. It may log, ignore,
    // return, or panic with the original payload; take no locks across it.
    let original = *ORIGINALS[slot]
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    original(error, ctx);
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

fn wrapper_slot(handler: ErrorHandler) -> Option<usize> {
    WRAPPERS
        .iter()
        .position(|&wrapper| same_handler(handler, wrapper))
}

#[derive(Clone, Copy)]
struct SlotRestore {
    original: ErrorHandler,
    had_resource: bool,
}

/// Per-run restoration record returned by [`install`].
pub(crate) struct HandlerRestoration {
    slots: [Option<SlotRestore>; WRAPPER_SLOTS],
}

impl Default for HandlerRestoration {
    fn default() -> Self {
        Self {
            slots: [None; WRAPPER_SLOTS],
        }
    }
}

/// Wrap the fallback error handler of the main world and every existing
/// sub-app, assigning each its own slot so distinct handlers are preserved.
pub(crate) fn install(app: &mut App) -> HandlerRestoration {
    let mut restoration = HandlerRestoration::default();
    if app.sub_apps().iter().count() > WRAPPER_SLOTS {
        eprintln!(
            "bevy_playtest: more than {WRAPPER_SLOTS} worlds — extra sub-app error \
             handlers are not wrapped for system_error capture"
        );
    }
    for (next_slot, sub_app) in app
        .sub_apps_mut()
        .iter_mut()
        .take(WRAPPER_SLOTS)
        .enumerate()
    {
        let world = sub_app.world_mut();
        let existing = world.fallback_error_handler();
        // Re-install over an unrestored wrapper (only possible after a hard
        // abort mid-run): unwrap to the real original rather than recursing.
        let original = match wrapper_slot(existing) {
            Some(old_slot) => *ORIGINALS[old_slot]
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
            None => existing,
        };
        let had_resource = world.contains_resource::<FallbackErrorHandler>();
        *ORIGINALS[next_slot]
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = original;
        world.insert_resource(FallbackErrorHandler(WRAPPERS[next_slot]));
        restoration.slots[next_slot] = Some(SlotRestore {
            original,
            had_resource,
        });
        if next_slot == 0 {
            INSERTED_RESOURCE.store(!had_resource, Ordering::Release);
        }
    }
    restoration
}

/// RAII guard: restores every wrapped world's original handler and resource
/// presence on every return or unwind path after installation.
pub(crate) struct ErrorHandlerGuard {
    app: *mut App,
    restoration: Option<HandlerRestoration>,
}

impl Drop for ErrorHandlerGuard {
    fn drop(&mut self) {
        if let Some(restoration) = self.restoration.take() {
            // SAFETY: the guard is created from the `&mut App` passed to the
            // driver and is dropped before that borrow's owner (the `App`) is
            // used again or dropped; the driver does not install a second guard
            // over the same app.
            restore(unsafe { &mut *self.app }, restoration);
        }
    }
}

/// Install wrappers and return a guard that restores them on drop.
pub(crate) fn install_guard(app: &mut App) -> ErrorHandlerGuard {
    let restoration = install(app);
    ErrorHandlerGuard {
        app: app as *mut App,
        restoration: Some(restoration),
    }
}

/// Restore every wrapped world's original handler and resource presence.
fn restore(app: &mut App, restoration: HandlerRestoration) {
    INSERTED_RESOURCE.store(false, Ordering::Release);
    for sub_app in app.sub_apps_mut().iter_mut() {
        let world = sub_app.world_mut();
        let existing = world.fallback_error_handler();
        let Some(slot) = wrapper_slot(existing) else {
            continue;
        };
        let Some(info) = restoration.slots[slot] else {
            continue;
        };
        if info.had_resource {
            world.insert_resource(FallbackErrorHandler(info.original));
        } else {
            world.remove_resource::<FallbackErrorHandler>();
        }
    }
}
