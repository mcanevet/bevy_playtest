//! The harness-owned capture routing rig (`screen` feature).
//!
//! History: this module used to host the informational
//! `screen_liveness` pixel-hash rule; the rule was retired by the
//! tier-B rules audit (no scenario-level catch anywhere in the
//! validation campaigns — its verdicts were evidence, never gating).
//! What survives is the capture WIRE the rest of the harness shares:
//! the ONE global `ScreenshotCaptured` observer and its sink,
//! drained between ticks and at run end (the authored-capture
//! engine routes its landings through it — B1), and the
//! perceptual-hash helper the capture clear-trap tripwire uses,
//! plus the render sub-app presence gate every GPU-reading
//! consumer attaches on (`render_liveness`'s informational camera
//! tracker was retired with it).

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_image::Image;

use crate::injected::HarnessInjected;

/// Downscale resolution for [`phash_4b`]: a 4×4 grid.
const GRID: usize = 4;

/// Downscale 4-byte-per-pixel data (RGBA8/BGRA8 — channel order is
/// irrelevant, luma weights keep within-driver consistency) to
/// GRID×GRID gray via box filter, then average-threshold into a
/// `u64`. `None` on degenerate input. Integer math only (Rec.601
/// luma): deterministic across platforms and float regimes.
pub fn phash_4b(pixels: &[u8], width: u32, height: u32) -> Option<u64> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || pixels.len() < w * h * 4 {
        return None;
    }
    let gray: Vec<u16> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p: &[u8; 4]| {
            ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u16
        })
        .collect();
    // Box-filter downscale. div_ceil keeps every cell >= 1 source px.
    let mut grid = [[0u32; GRID]; GRID];
    for (gy, row) in grid.iter_mut().enumerate() {
        for (gx, cell) in row.iter_mut().enumerate() {
            let x0 = (gx * w).div_ceil(GRID);
            let x1 = ((gx + 1) * w).div_ceil(GRID);
            let y0 = (gy * h).div_ceil(GRID);
            let y1 = ((gy + 1) * h).div_ceil(GRID);
            let (mut sum, mut n) = (0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += u64::from(gray[y * w + x]);
                    n += 1;
                }
            }
            *cell = u32::try_from(sum / n.max(1)).unwrap_or(u32::MAX);
        }
    }
    let mean = f64::from(grid.iter().flatten().sum::<u32>()) / (GRID * GRID) as f64;
    let mut hash = 0u64;
    for (gy, row) in grid.iter().enumerate() {
        for (gx, &v) in row.iter().enumerate() {
            if f64::from(v) > mean {
                hash |= 1 << (gy * GRID + gx);
            }
        }
    }
    Some(hash)
}

/// A render sub-app is present (the primary `RenderApp`, or the
/// `pipelined_rendering` `RenderExtractApp` when ExtractPlugin is
/// never added because `RenderCreation` failed). Everything that
/// reads back GPU output gates its attachment on this — honestly
/// "not evaluated" when absent.
///
/// Lives here (`screen` feature) because the authored-capture
/// engine is its only consumer; if a render-only consumer ever
/// appears, lift it out of this screen-gated module (e.g. into a
/// `render`-gated `discovery` helper) rather than adding `screen`.
pub(crate) fn render_sub_app_present(app: &App) -> bool {
    if app.get_sub_app(bevy_render::RenderApp).is_some() {
        return true;
    }
    // `pipelined_rendering` is non-wasm upstream (`pub mod` carries
    // `#[cfg(not(target_arch = "wasm32"))]`); on wasm the RenderApp is
    // never shipped away, so the primary lookup alone is the whole
    // truth there.
    #[cfg(not(target_arch = "wasm32"))]
    {
        app.get_sub_app(bevy_render::pipelined_rendering::RenderExtractApp)
            .is_some()
    }
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
}

/// The capture-routing rig. Driver-loop invoked ([`Self::tick`]
/// after each `app.update()`, [`Self::finish`] after the loop) —
/// never a scheduled system.
pub(crate) struct CaptureRig {
    /// Global `ScreenshotCaptured` observer entity (spawned by
    /// [`Self::ensure_observer`]).
    observer: Option<Entity>,
    /// Screenshot observer sink: (request entity, landed image).
    /// None of these are the rig's own (it issues no requests —
    /// the capture engine and the game do); they are drained and
    /// routed back to the driver every tick.
    sink: std::sync::Arc<std::sync::Mutex<Vec<(Entity, Image)>>>,
}

impl CaptureRig {
    /// World-side prerequisites for the rig: an asset store for
    /// the target image. Absence (a headless server app without
    /// bevy_asset, or an app torn down mid-run) means the wire is
    /// not attached at all.
    pub(crate) fn attachable(world: &World) -> bool {
        // `Assets<Image>` presence also implies the render plugins
        // built (bevy_render registers the asset store); combined
        // with the driver's render-sub-app gate this is the honest
        // "worth attaching" test.
        world.contains_resource::<bevy_asset::Assets<Image>>()
    }

    /// Create the rig. World mutation is deferred to
    /// [`Self::ensure_observer`].
    pub(crate) fn new() -> Self {
        let sink: std::sync::Arc<std::sync::Mutex<Vec<(Entity, Image)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        Self {
            observer: None,
            sink,
        }
    }

    /// Spawn the ONE global capture observer (idempotent). Every
    /// `ScreenshotCaptured` (the game's own or the capture engine's
    /// authored requests) funnels into the sink; ownership is
    /// decided by entity pairing at drain time.
    ///
    /// B1 (round-1 review): the authored-capture wire DEPENDS on
    /// this observer existing — before this split the observer
    /// spawned lazily behind a 2D cadence gate, and in
    /// Camera3D-only apps authored readbacks fired
    /// `ScreenshotCaptured` into a world with no listener and
    /// vanished. The driver demands the observer whenever the
    /// scenario authors captures.
    pub(crate) fn ensure_observer(&mut self, world: &mut World) {
        if self.observer.is_some() {
            return;
        }
        let sink = std::sync::Arc::clone(&self.sink);
        let observer = world
            .add_observer(
                move |trigger: On<bevy_render::view::screenshot::ScreenshotCaptured>| {
                    sink.lock()
                        .unwrap()
                        .push((trigger.entity, trigger.image.clone()));
                },
            )
            .insert(HarnessInjected)
            .id();
        self.observer = Some(observer);
    }

    /// Driver-loop tick hook (after `app.update()`): drain the
    /// observer sink and hand the landings back for routing.
    pub(crate) fn tick(&mut self, _world: &mut World) -> Vec<(Entity, Image)> {
        std::mem::take(&mut *self.sink.lock().unwrap())
    }

    /// Post-run hook: GPU wait-poll (so a readback still in flight
    /// can land) + sink drain + direct channel drain (escape hatch
    /// for landings that arrived after the last tick — no schedule
    /// tick exists in the post-run phase, so the scheduled channel
    /// consumer is gone and the raw channel is swept here).
    pub(crate) fn finish(self, world: &mut World) -> Vec<(Entity, Image)> {
        if let Some(device) = world.get_resource::<bevy_render::renderer::RenderDevice>() {
            let _ = device
                .wgpu_device()
                .poll(bevy_render::render_resource::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
        }
        let mut unowned: Vec<(Entity, Image)> = std::mem::take(&mut *self.sink.lock().unwrap());
        if let Some(chan) =
            world.get_resource::<bevy_render::view::screenshot::CapturedScreenshots>()
        {
            let chan = chan.lock().unwrap();
            while let Ok(landed) = chan.try_recv() {
                unowned.push(landed);
            }
        }
        unowned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phash_uniform_frame_is_zero() {
        let px = vec![128u8; 32 * 32 * 4];
        let h = phash_4b(&px, 32, 32).expect("uniform frame hashes");
        assert_eq!(h, 0, "every cell equals the mean: no bits set");
    }

    #[test]
    fn phash_split_frame_has_half_bits_set() {
        // Left half dark, right half bright.
        let mut px = vec![0u8; 32 * 32 * 4];
        for y in 0..32 {
            for x in 16..32 {
                let i = (y * 32 + x) * 4;
                px[i] = 255;
                px[i + 1] = 255;
                px[i + 2] = 255;
            }
        }
        let h = phash_4b(&px, 32, 32).expect("split frame hashes");
        assert_eq!(h.count_ones(), (GRID * GRID / 2) as u32);
    }

    #[test]
    fn phash_small_square_flips_covered_cells_only() {
        let mut px = vec![0u8; 32 * 32 * 4];
        // One bright 8×8 square in the top-left cell.
        for y in 0..8 {
            for x in 0..8 {
                let i = (y * 32 + x) * 4;
                px[i] = 255;
                px[i + 1] = 255;
                px[i + 2] = 255;
            }
        }
        let h = phash_4b(&px, 32, 32).expect("square frame hashes");
        assert_eq!(h.count_ones(), 1);
    }

    #[test]
    fn phash_sub_cell_motion_is_invisible() {
        let frame = |ox: usize| {
            let mut px = vec![0u8; 32 * 32 * 4];
            // Bright left half; the bright/dark boundary shifts by a
            // couple of pixels — sub-cell for a 32px-wide frame
            // (cells are 8px).
            for y in 0..32 {
                for x in 0..18 + ox {
                    let i = (y * 32 + x) * 4;
                    px[i] = 255;
                    px[i + 1] = 255;
                    px[i + 2] = 255;
                }
            }
            px
        };
        assert_eq!(
            phash_4b(&frame(0), 32, 32),
            phash_4b(&frame(2), 32, 32),
            "sub-cell drift must not flip a cell"
        );
    }

    #[test]
    fn phash_refuses_degenerate_inputs() {
        assert_eq!(phash_4b(&[], 32, 32), None);
        assert_eq!(phash_4b(&[0u8; 16], 0, 0), None);
        assert_eq!(phash_4b(&[0u8; 16], 4, 4), None, "too few bytes");
    }
}
