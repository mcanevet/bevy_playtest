//! Scenario-authored captures — the walkthrough build's engine
//! (`scenario-captures` feature).
//!
//! A scenario authors `captures: [{ frame, tag, caption, ... }]`;
//! this engine fulfills them: for each capture a harness-owned
//! capture CAMERA renders the game's view into a private offscreen
//! `Image` at the trigger (plus settle) frame, the readback lands
//! asynchronously, and the engine persists it as a PNG under a
//! run-indexed outdir and records the row in the report and the
//! manifest. Walkthrough evidence cannot silently vanish: a capture
//! that never lands is a GATING `capture_unfulfilled` finding
//! (D6a), and a landed capture that is near-uniform and matches
//! the capture camera's effective clear color trips the GATING
//! `capture_clear_trap` tripwire (D5) unless the author opts out
//! with `expect_clear`.
//!
//! # Design (memo-locked, round-2 READY)
//!
//! - **Rig extension, not a sibling (D2)**: one capture wire, one
//!   sink, one pending map — the screen-liveness rig owns the
//!   observer and the between-tick drain discipline; this engine
//!   discriminates its pending entries by PURPOSE (liveness
//!   sample vs authored capture) and takes PRECEDENCE over the
//!   liveness cadence (NG-4: an authored capture never waits for
//!   a liveness sample to finish; per-target one-in-flight is
//!   preserved because the two purposes use DISTINCT targets).
//!   An authored capture request is STICKY (D2-ii): on skip it
//!   re-attempts next tick until served; a slow GPU may delay an
//!   authored capture, it may never silently drop one.
//! - **Capture-camera contract (D3)**: the game camera is cloned
//!   (full `EntityCloner` clone, minus the `RenderTarget` which
//!   is replaced) into a fresh entity carrying
//!   `RenderTarget::Image` FROM BIRTH — clone-at-spawn makes the
//!   camera `is_added()` on its first pass so `camera_system`
//!   computes `target_info` immediately (mutating an existing
//!   camera's `RenderTarget` does NOT reliably trigger the
//!   recompute — the bevy_mcp_harness scar). The clone is tagged
//!   [`HarnessInjected`] so it stays out of every census and
//!   camera-sensitive oracle query.
//! - **Selection rule (R2)**: run lazily at the FIRST authored
//!   need. Exactly one game camera ⇒ take it. Else the
//!   highest-`order` camera targeting a window; ties at the top
//!   order ⇒ the capture is unfulfilled with the candidate list
//!   named — never a guess.
//! - **Triggers**: `frame` (+`settle_frames`) fires at the
//!   authored absolute tick; `on_transition` fires when a
//!   reflected resource's field (reflect-compared value; an
//!   absent `from`/`to` matches any) transitions, on EVERY
//!   occurrence (multi-fire, D5a), with a settle countdown per
//!   occurrence. `on_event` is rejected at load (fast-follow).
//! - **Persistence (D6/R1)**: PNG via the `image` crate directly
//!   (upstream `save_to_disk` requires an AssetServer; the
//!   driver-loop context has none), written ATOMICALLY (temp
//!   file + rename inside the run outdir — a crash mid-write can
//!   leave an orphan temp file, never a truncated PNG mistaken
//!   for evidence). The manifest `captures.json` is written at
//!   finish, rows sorted by requested frame. Outdirs are
//!   run-indexed exclusive-create (`<root>/<scenario>/<n>/`) so
//!   reruns never touch each other's files.
//! - **Verdict isolation**: digests land in the report row but
//!   never join the pass/fail verdict; the ONLY capture findings
//!   are the two gating rules above. Conversely, landed captures
//!   never flip a pass.
//! - **Honest gaps**: multi-camera composites are not captured
//!   (the single highest-priority camera's view is); a camera
//!   rendering to its own image target is selected only by the
//!   window rule when nothing else exists.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bevy_asset::RenderAssetUsages;
use bevy_camera::{Camera, ClearColor, ClearColorConfig, RenderTarget};
use bevy_ecs::entity::EntityCloner;
use bevy_ecs::prelude::Entity;
use bevy_ecs::query::Without;
use bevy_ecs::world::World;
use bevy_image::Image;
use bevy_render::render_resource::TextureFormat;

use crate::injected::HarnessInjected;
use crate::rules::Rule;
use crate::scenario::{CaptureSpec, Scenario};
use crate::state::{ReportCapture, Violations};

/// Default offscreen capture target resolution (D3c): 1280x720.
pub const CAPTURE_W: u32 = 1280;
pub const CAPTURE_H: u32 = 720;

/// Clear-trap threshold: a capture whose pixels are MORE than
/// this fraction near-uniform AND match the capture camera's
/// effective clear color (within tolerance) trips (D5/NG-5). A
/// scene that draws anything at 1280x720 covers >1% of the image
/// except at extreme zooms.
const CLEAR_TRAP_FRACTION: f64 = 0.99;

/// Per-channel tolerance for matching a pixel to the clear color
/// (quantization noise between the rendered clear and the
/// sRGB-encoded readback).
const CLEAR_COLOR_TOLERANCE: i32 = 3;

/// One authored occurrence's runtime state machine (Pending →
/// InFlight → Landed/Unfulfilled). A capture may fire MANY times
/// (D5a multi-fire); each OCCURRENCE gets its own entry.
//
// Landed carries the full readback Image; the other variants
// are tiny. Boxing would churn every landing path for no gain —
// the state machine is fully engine-internal and short-lived.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub(crate) enum Slot {
    /// Waiting for its trigger (frame countdown or transition
    /// watch). `fire_at` is the absolute tick the REQUEST should
    /// be dispatched (trigger frame + settle).
    Pending { fire_at: Option<u64> },
    /// Request dispatched; readback in flight.
    InFlight { dispatched_at: u64 },
    /// Landed (terminal for FRAME captures; transition captures
    /// re-arm to Pending in record_landing). The image itself
    /// lives in `landed_evidence` the moment it pairs (B2); the
    /// slot's Landed state is only wire bookkeeping for the
    /// unfulfilled audit.
    Landed,
    /// Terminal failure with the loud reason (becomes a
    /// capture_unfulfilled finding at finish).
    Unfulfilled(String),
}

/// The walkthrough capture engine. Constructed per run by the
/// driver when the scenario authors captures. Runs alongside the
/// screen-liveness rig (which owns the observer and the sink);
/// this engine owns the authored bookkeeping and the persistence.
pub(crate) struct CaptureEngine {
    /// Authored specs, by index (stable across the run).
    specs: Vec<CaptureSpec>,
    /// State machine per spec index (frame captures: one
    /// occurrence each; transition captures: the CURRENT
    /// occurrence until it lands, then re-armed Pending).
    slots: Vec<Slot>,
    /// Settled-fire counters for on_transition captures: a
    /// trigger fired at tick T; the request dispatches at
    /// T + settle. A capture may fire MANY times (D5a); each
    /// occurrence pushes a (index, fire_at) and appends a row.
    queued_fires: Vec<(usize, u64)>,
    /// Per-spec last observed transition value (as comparable
    /// text), for on_transition edge detection. None = not yet
    /// observed (the first observation establishes the baseline
    /// and never fires — a transition needs a from-side).
    transition_seen: Vec<Option<String>>,
    /// Resolution for the offscreen target.
    resolution: (u32, u32),
    /// Allocated run outdir (`<root>/<scenario>/<n>/`),
    /// exclusive-created at construction. `None` when
    /// allocation failed (every capture then reports the
    /// allocation failure loudly — never a silent pass).
    outdir: Option<PathBuf>,
    /// The capture camera clone (spawned lazily at first
    /// dispatch) and its private target image handle.
    camera: Option<Entity>,
    target_handle: Option<bevy_asset::Handle<Image>>,
    /// Request entity -> (capture index, dispatch tick). OUR
    /// pending map: pairing by entity decides ownership between
    /// the two wire users (D2-i) — the rig pairs sink entries
    /// against ITS map and ROUTES the rest here; every entry in
    /// this map is an authored request by construction.
    pending: HashMap<Entity, (usize, u64)>,
    /// LANDED occurrence evidence, appended the MOMENT a readback
    /// pairs (B2: mid-run landings must survive the multi-fire
    /// re-arm; the slot goes back to watching while the image is
    /// retained here for finish-time persistence and judging).
    landed_evidence: Vec<(usize, u64, Image)>,
    /// Per-spec count of OBSERVED transition occurrences (N1:
    /// the unfulfilled audit must never claim "never observed"
    /// after a transition fired — false evidence is worse than
    /// silence). Counts edge hits in watch_transitions.
    observed_fires: Vec<u32>,
    /// Per-spec last resource-watch error (N1: a permanently
    /// unresolvable resource names its error in the unfulfilled
    /// reason, never masquerades as "never observed").
    watch_errors: Vec<Option<String>>,
}

/// Where captures persist when the scenario does not name a
/// root. Kept next to the run's artifacts: `<temp>/
/// bevy_playtest/captures/`. Scenario-authored roots are used
/// verbatim (OQ5: a scenario field, never an env var — the
/// battery strips every BEVY_PLAYTEST_* variable).
fn default_captures_root() -> PathBuf {
    std::env::temp_dir().join("bevy_playtest").join("captures")
}

impl CaptureEngine {
    /// Construct the engine for a scenario that authors
    /// captures. `scenario_name` is the directory-safe scenario
    /// identity (falls back to "unnamed"); the run outdir is
    /// allocated exclusively so reruns never overwrite.
    pub(crate) fn new(scenario: &Scenario, scenario_name: Option<&str>) -> Self {
        let specs = scenario.captures.clone();
        let n = specs.len();
        let resolution = scenario
            .captures_resolution
            .unwrap_or((CAPTURE_W, CAPTURE_H));
        let transition_seen = specs.iter().map(|_| None).collect::<Vec<_>>();
        let mut slots = Vec::with_capacity(n);
        for spec in &specs {
            if let Some(frame) = spec.frame {
                slots.push(Slot::Pending {
                    fire_at: Some(frame + spec.settle_frames.unwrap_or(0)),
                });
            } else if spec.on_transition.is_some() {
                slots.push(Slot::Pending { fire_at: None });
            } else {
                // Validation rejects on_event and no-trigger forms
                // at load; unreachable here. Loud, not silent.
                slots.push(Slot::Unfulfilled(
                    "validation should have rejected this trigger form".to_string(),
                ));
            }
        }
        // Run-indexed exclusive-create outdir allocation (D6):
        // try n = 0, 1, 2, ... until create_dir succeeds. A
        // concurrent second run therefore lands in a distinct
        // directory; overwriting a previous run's files is
        // impossible by construction.
        let root = scenario
            .captures_root
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(default_captures_root);
        let scenario_slug = sanitize_dir_name(scenario_name.unwrap_or("unnamed"));
        let parent = root.join(scenario_slug);
        let mut outdir = None;
        for i in 0..1000u32 {
            let candidate = parent.join(i.to_string());
            if std::fs::create_dir_all(&parent).is_ok() && std::fs::create_dir(&candidate).is_ok() {
                outdir = Some(candidate);
                break;
            }
        }
        Self {
            specs,
            slots,
            queued_fires: Vec::new(),
            transition_seen,
            resolution,
            outdir,
            camera: None,
            target_handle: None,
            pending: HashMap::new(),
            landed_evidence: Vec::new(),
            observed_fires: vec![0; scenario.captures.len()],
            watch_errors: vec![None; scenario.captures.len()],
        }
    }

    /// Record one AUTHORED landing the rig routed to us (D2-i):
    /// (request entity, image). The dispatch tick comes from OUR
    /// pending map (inserted at dispatch time). Moves the slot's
    /// current occurrence to Landed. Non-authored entities (the
    /// game's own screenshots) pair with nothing here and are
    /// dropped — the rule never judges the game's own tooling.
    pub(crate) fn route_landed(&mut self, entity: Entity, image: Image) {
        self.record_landing(entity, image);
    }

    /// Record one AUTHORED landing the rig paired for us:
    /// (request entity, image, dispatch tick). Moves the slot's
    /// current occurrence to Landed.
    pub(crate) fn record_landing(&mut self, entity: Entity, image: Image) {
        let Some((index, dispatched_at)) = self.pending.remove(&entity) else {
            // Not ours (cannot happen — the rig pairs via OUR
            // pending map); ignore defensively.
            return;
        };
        // Retain the landing the moment it pairs (B2): the
        // evidence vec is the source of truth at finish; the SLOT
        // tracks only the CURRENT occurrence's wire state.
        self.landed_evidence
            .push((index, dispatched_at, image.clone()));
        if self.specs[index].on_transition.is_some() {
            // Multi-fire (D5a): back to watching immediately —
            // the slot never rests on a landed transition
            // occurrence.
            self.slots[index] = Slot::Pending { fire_at: None };
        } else {
            self.slots[index] = Slot::Landed;
        }
    }

    /// Between-tick hook (after the screen-liveness rig's tick):
    /// watch transitions, and dispatch DUE requests (frame and
    /// transition alike) when our target is free. Sticky retry:
    /// a due request that cannot dispatch stays due (it retries
    /// every tick until served; D2-ii).
    pub(crate) fn tick(&mut self, world: &mut World, tick: u64) {
        // 1. Transition watch (on BEFORE firing: a change this
        //    tick queues a fire with settle counted from here).
        self.watch_transitions(world, tick);

        // 2. Dispatch all due captures. Our own target is free
        //    iff no authored request is outstanding (one in
        //    flight per target — the upstream duplicate-target
        //    discipline; our target is PRIVATE to the engine, so
        //    the liveness rig's occupancy never blocks us and
        //    ours never blocks it).
        if self.pending.is_empty() {
            // Frame captures due this tick (sticky: dispatch on
            // the FIRST free tick at-or-after fire_at).
            let mut due: Vec<usize> = Vec::new();
            for (index, slot) in self.slots.iter().enumerate() {
                if let Slot::Pending {
                    fire_at: Some(fire_at),
                } = slot
                {
                    if *fire_at <= tick {
                        due.push(index);
                    }
                }
            }
            for index in due {
                self.dispatch(world, index, tick);
                if !self.pending.is_empty() {
                    // One in flight: later due captures stay
                    // Pending and retry next tick (D2-ii).
                    break;
                }
            }
            // Queued transition fires: earliest first (FIFO
            // matches the wire). Pop by POSITION (B3): retaining
            // by index would wipe EVERY queued occurrence of the
            // same spec — two rapid transitions queue two
            // occurrences and both must eventually dispatch.
            if self.pending.is_empty() {
                if let Some(pos) = self
                    .queued_fires
                    .iter()
                    .position(|&(_, fire_at)| fire_at <= tick)
                {
                    let (index, _fire_at) = self.queued_fires.remove(pos);
                    self.dispatch(world, index, tick);
                }
            }
        }
        // (Re-arm now happens in record_landing, the moment a
        // transition occurrence's readback pairs — B2: mid-run
        // landings must immediately return the slot to watching
        // while their images are retained as evidence.)
    }

    /// Fire detection for `on_transition` captures: read the
    /// reflected resource field, compare to the baseline, queue a
    /// fire on change. Errors never fire and never abort the run;
    /// the LATEST error is remembered per spec and the run-end
    /// unfulfilled audit NAMES it when the resource was never
    /// resolvable across the whole run (a resource that arrives
    /// late simply starts watching — first observation is the
    /// baseline).
    fn watch_transitions(&mut self, world: &World, tick: u64) {
        use bevy_reflect::GetPath;
        let Some(atr) = world.get_resource::<bevy_ecs::reflect::AppTypeRegistry>() else {
            return;
        };
        let atr = atr.read();
        for index in 0..self.specs.len() {
            let Some(tr) = self.specs[index].on_transition.clone() else {
                continue;
            };
            if !matches!(self.slots[index], Slot::Pending { fire_at: None }) {
                // Not in the watching state (in flight, landed
                // awaiting re-arm, or terminal): skip.
                continue;
            }
            let view = match crate::invariant_eval::reflect_resource(world, &atr, &tr.resource) {
                Ok(v) => v,
                Err(why) => {
                    // Unknown-for-now is common early (registration
                    // races); remember the LATEST error so a
                    // permanently unresolvable resource names it
                    // at the unfulfilled audit (N1).
                    self.watch_errors[index] = Some(why);
                    continue;
                }
            };
            let current: Option<String> = match &view {
                crate::invariant_eval::ResourceView::Absent => continue,
                crate::invariant_eval::ResourceView::Value(value) => {
                    match tr.field.as_deref() {
                        None => Some(render_reflect_value(value.as_partial_reflect())),
                        Some(field) => {
                            // Same segment-walk the state digest and
                            // consistency oracle use (enum-variant
                            // segments confirm; named fields route).
                            // GetPath is implemented on Reflect (the
                            // resource value is fully reflected), and
                            // the walk ends on a Reflect leaf (the
                            // consistency oracle's helper pattern).
                            let mut current: &dyn bevy_reflect::Reflect = value.as_reflect();
                            let mut resolved = true;
                            for segment in field.split('.').filter(|s| !s.is_empty()) {
                                let is_variant = matches!(
                                    current.as_partial_reflect().reflect_ref(),
                                    bevy_reflect::ReflectRef::Enum(e)
                                    if e.variant_name() == segment
                                );
                                if is_variant {
                                    // Variant confirmation: consume the
                                    // segment and stay on the enum.
                                    continue;
                                }
                                let seg = format!(".{segment}");
                                match current
                                    .reflect_path(seg.as_str())
                                    .ok()
                                    .and_then(|next| next.try_as_reflect())
                                {
                                    Some(next) => current = next,
                                    None => {
                                        resolved = false;
                                        break;
                                    }
                                }
                            }
                            resolved.then(|| render_reflect_value(current.as_partial_reflect()))
                        }
                    }
                }
            };
            let Some(current) = current else {
                // Field unresolvable NOW (resource shape differs or
                // not yet populated); leave the baseline alone
                // rather than treat unresolvable as a value.
                continue;
            };
            match &self.transition_seen[index] {
                None => self.transition_seen[index] = Some(current),
                Some(prev) if *prev != current => {
                    // From/to filters (both optional; absent
                    // matches any). Compare against the OBSERVED
                    // previous value and the current value as
                    // reflect text.
                    let from_ok = tr.from.as_deref().is_none_or(|f| f == prev);
                    let to_ok = tr.to.as_deref().is_none_or(|t| t == current);
                    if from_ok && to_ok {
                        self.observed_fires[index] += 1;
                        let settle = self.specs[index].settle_frames.unwrap_or(0);
                        let fire_at = tick + settle;
                        self.queued_fires.push((index, fire_at));
                    }
                    self.transition_seen[index] = Some(current);
                }
                Some(_) => {}
            }
        }
    }

    /// Whether the capture target has no request in flight
    /// (upstream despawns duplicate-target requests — one in
    /// flight per target).
    fn target_free(&self) -> bool {
        self.pending.is_empty()
    }

    /// Dispatch the screenshot request for capture `index` at
    /// `tick`: lazily select+clone the capture camera (first
    /// dispatch only), then spawn the request entity. Selection
    /// failure (no camera / ambiguous) resolves the slot to
    /// Unfulfilled immediately with the candidates named.
    fn dispatch(&mut self, world: &mut World, index: usize, tick: u64) {
        if self.camera.is_none() && !self.ensure_capture_camera(world, index) {
            return; // slot already Unfulfilled by the selector
        }
        debug_assert!(self.target_free());
        let handle = self
            .target_handle
            .clone()
            .expect("ensure_capture_camera guarantees the handle");
        let request_entity = world
            .spawn((
                bevy_render::view::screenshot::Screenshot::image(handle),
                HarnessInjected,
            ))
            .id();
        world.flush();
        self.pending.insert(request_entity, (index, tick));
        self.slots[index] = Slot::InFlight {
            dispatched_at: tick,
        };
    }

    /// Lazy camera selection + clone (D3/R2). True on success.
    /// Failure resolves the slot to Unfulfilled (candidates
    /// named) and returns false.
    fn ensure_capture_camera(&mut self, world: &mut World, index: usize) -> bool {
        let selection = select_capture_camera(world);
        match selection {
            Ok(src) => {
                // Private offscreen target image: render-world
                // only (readbacks arrive as fresh CPU images).
                let (w, h) = self.resolution;
                let mut target =
                    Image::new_target_texture(w, h, TextureFormat::Rgba8UnormSrgb, None);
                target.asset_usage = RenderAssetUsages::RENDER_WORLD;
                let handle = world
                    .resource_mut::<bevy_asset::Assets<Image>>()
                    .add(target);
                self.target_handle = Some(handle.clone());
                // Clone-at-spawn (D3): full clone of the game
                // camera into a fresh entity whose RenderTarget is
                // REPLACED with our image FROM BIRTH — is_added()
                // is true on the clone's first pass, so
                // camera_system computes target_info immediately
                // (the mutate-in-place recompute trap does not
                // apply).
                //
                // Deny subtlety (bevy 0.20 EntityCloner): a denied
                // component PROPAGATES the denial to everything
                // requiring it — denying RenderTarget naively
                // would also deny Camera (#[require(RenderTarget)])
                // and, transitively, Camera2d — producing a camera
                // PROXY that renders nothing. The scoped
                // `without_required_by_components` mode denies
                // ONLY the target component; Camera and friends
                // clone normally.
                let mut cloner_builder = EntityCloner::build_opt_out(world);
                cloner_builder.without_required_by_components(|b| {
                    b.deny::<bevy_camera::RenderTarget>();
                });
                cloner_builder.deny::<HarnessInjected>();
                let mut cloner = cloner_builder.finish();
                let dst = cloner.spawn_clone(world, src);
                world
                    .entity_mut(dst)
                    .insert((RenderTarget::Image(handle.into()), HarnessInjected));
                self.camera = Some(dst);
                true
            }
            Err(why) => {
                self.slots[index] = Slot::Unfulfilled(why);
                false
            }
        }
    }

    /// Post-run (FINISH): GPU wait-poll once (idempotent with the
    /// rig's — a second poll is cheap) so late readbacks from the
    /// final frames land; sweep the direct channel for OUR
    /// requests; persist PNGs + manifest; emit findings; produce
    /// the report rows. Runs OUTSIDE the panic boundary (the
    /// driver's finish seam) so pre-crash landings survive (T10).
    pub(crate) fn finish(
        mut self,
        world: &mut World,
        violations: &mut Violations,
    ) -> Vec<ReportCapture> {
        if let Some(device) = world.get_resource::<bevy_render::renderer::RenderDevice>() {
            let _ = device
                .wgpu_device()
                .poll(bevy_render::render_resource::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
        }
        // Direct channel drain (post-run escape hatch: no
        // schedule ticks here). Pair by OUR pending map; the rig
        // sweeps the same channel for ITS entries and leaves ours
        // (pairing is by entity; both sweeps coexist).
        let mut stranded: Vec<(usize, u64, Image)> = Vec::new();
        if let Some(chan) =
            world.get_resource::<bevy_render::view::screenshot::CapturedScreenshots>()
        {
            let chan = chan.lock().unwrap();
            while let Ok((entity, image)) = chan.try_recv() {
                if let Some((index, dispatched_at)) = self.pending.remove(&entity) {
                    // Face 2 of R2-1: a straggler rescued HERE is
                    // a real landing — the SLOT must tell the
                    // truth afterwards (frame captures land,
                    // transition captures re-arm to watching).
                    // Without this, an InFlight slot would still
                    // report "never landed" next to its own
                    // landed row: evidence and findings may never
                    // contradict.
                    self.slots[index] = if self.specs[index].on_transition.is_some() {
                        Slot::Pending { fire_at: None }
                    } else {
                        Slot::Landed
                    };
                    stranded.push((index, dispatched_at, image));
                }
            }
        }
        // R2-1 (audit/evidence desync): landed counts per spec,
        // computed BEFORE landed_evidence is consumed — the
        // source of truth the unfulfilled audit must consult.
        // (The previous fulfillment-skip read the vec AFTER
        // mem::take, i.e. always empty: healthy multi-fire runs
        // shipped a false "no occurrence landed" gating finding
        // next to their own 3/3 landed PNGs.)
        let mut landed_counts: Vec<u32> = vec![0; self.specs.len()];
        for (index, _, _) in self.landed_evidence.iter() {
            landed_counts[*index] += 1;
        }
        for (index, _, _) in stranded.iter() {
            landed_counts[*index] += 1;
        }
        // Landed evidence (B2): every mid-run pairing already
        // retained its image in `landed_evidence`; the finish
        // channel sweep contributes any stragglers. The SLOTS
        // carry only wire state; the audit reads slots AND these
        // counts together.
        let mut occ: Vec<(usize, u64, Image)> = std::mem::take(&mut self.landed_evidence);
        occ.extend(stranded);
        // Sort by dispatch tick: the manifest and rows are
        // deterministic in LANDING order per occurrence.
        occ.sort_by_key(|(index, dispatched, _)| (*dispatched, *index));

        let mut rows: Vec<ReportCapture> = Vec::new();
        // Walkthrough doc sections (tag, png file, requested
        // frame, landed frame, caption, tripwire status) — only
        // for captures that PERSISTED and were judged.
        let mut walkthrough: Vec<WalkthroughSection> = Vec::new();
        for (index, dispatched_at, image) in occ {
            let spec = &self.specs[index];
            let digest = crate::discovery::screen_liveness::phash_4b(
                image.data.as_deref().unwrap_or_default(),
                image.width(),
                image.height(),
            );
            // Persist (D6): tag + requested-frame filename. The
            // REQUESTED frame is the authored trigger (the
            // scenario-author's timeline); it is the memo's
            // occurrence-disambiguation key (a multi-fire
            // transition tag never collides with itself).
            let requested_frame = requested_frame_of(spec, index, dispatched_at);
            let file = format!("{}_{requested_frame}.png", spec.tag);
            let tripwire = self.judge_one(world, index, &image, violations, spec);
            if let Some(dir) = &self.outdir {
                let path = dir.join(&file);
                match encode_png(&image, &path) {
                    Ok(()) => {}
                    Err(why) => {
                        // A PNG that failed to write is missing
                        // evidence: LOUD, never silent.
                        violations.report(
                            Rule::CaptureUnfulfilled.name(),
                            &spec.tag,
                            format!(
                                "capture '{tag}' landed but its PNG could not be \
                                 written to {path}: {why}",
                                tag = spec.tag,
                                path = path.display()
                            ),
                            dispatched_at,
                        );
                        continue;
                    }
                }
            } else {
                // Outdir allocation failed at construction:
                // evidence cannot persist — report it.
                violations.report(
                    Rule::CaptureUnfulfilled.name(),
                    &spec.tag,
                    "capture landed but the run outdir could not be created \
                     (captures_root unwritable?) — the PNG cannot persist"
                        .to_string(),
                    dispatched_at,
                );
                continue;
            }
            rows.push(ReportCapture {
                tag: spec.tag.clone(),
                requested_frame,
                landed_frame: dispatched_at,
                digest,
                caption: spec.caption.clone(),
                outdir: self.outdir.as_ref().map(|p| p.display().to_string()),
            });
            if self.outdir.is_some() {
                // Persisted and judged: a walkthrough section for
                // this capture (the doc refers to the PNG on disk).
                walkthrough.push(WalkthroughSection {
                    tag: spec.tag.clone(),
                    file: file.clone(),
                    requested_frame,
                    landed_frame: dispatched_at,
                    caption: spec.caption.clone(),
                    tripwire_status: tripwire.clone(),
                });
            }
        }
        // Manifest (D6/R1): sorted by requested frame, written
        // even on partial runs (crash evidence survives). The
        // header carries the expected-vs-landed count (D6a).
        let mut walkthrough_status: std::collections::HashMap<(String, u64), Option<String>> =
            std::collections::HashMap::new();
        for section in &walkthrough {
            walkthrough_status.insert(
                (section.tag.clone(), section.requested_frame),
                section.tripwire_status.clone(),
            );
        }
        if let Some(dir) = &self.outdir {
            let mut manifest_rows = rows.clone();
            manifest_rows.sort_by_key(|r| (r.requested_frame, r.landed_frame));
            let manifest = ManifestDoc {
                expected: self.specs.len() as u64,
                landed: rows.len() as u64,
                captures: manifest_rows
                    .iter()
                    .map(|r| ManifestRow {
                        tag: r.tag.clone(),
                        requested_frame: r.requested_frame,
                        landed_frame: r.landed_frame,
                        digest: r.digest,
                        caption: r.caption.clone(),
                        tripwire_status: walkthrough_status
                            .get(&(r.tag.clone(), r.requested_frame))
                            .cloned()
                            .flatten(),
                    })
                    .collect(),
            };
            match serde_json::to_string_pretty(&manifest) {
                Ok(json) => {
                    // Atomic manifest write too: a truncated
                    // manifest would look like an empty run.
                    let path = dir.join("captures.json");
                    let tmp = dir.join("captures.json.tmp");
                    if std::fs::write(&tmp, json)
                        .and_then(|_| std::fs::rename(&tmp, &path))
                        .is_err()
                    {
                        // The PNGs survive; the manifest failure
                        // is disclosed as a violation — evidence
                        // never silently degrades.
                        violations.report(
                            Rule::CaptureUnfulfilled.name(),
                            "captures.json",
                            "the capture manifest could not be written — \
                             PNGs may exist without an index (check \
                             captures_root writability)"
                                .to_string(),
                            0,
                        );
                    }
                }
                Err(why) => {
                    violations.report(
                        Rule::CaptureUnfulfilled.name(),
                        "captures.json",
                        format!("the capture manifest could not be serialized: {why}"),
                        0,
                    );
                }
            }
            // The walkthrough doc (the build's named goal):
            // markdown referring to the landed PNGs, sorted on
            // the authored timeline. Written under the same
            // evidence contract — failure discloses, never
            // silently degrades.
            let mut doc = String::new();
            doc.push_str("# Walkthrough\n\n");
            doc.push_str(&format!(
                "Scenario-authored captures: {} expected, {} landed.\n\n",
                self.specs.len(),
                rows.len()
            ));
            for section in &walkthrough {
                doc.push_str("## ");
                doc.push_str(&section.tag);
                doc.push('\n');
                if let Some(caption) = &section.caption {
                    doc.push('\n');
                    doc.push_str(caption);
                    doc.push('\n');
                }
                doc.push_str(&format!(
                    "\nTrigger frame {}, landed at frame {}.\n\n",
                    section.requested_frame, section.landed_frame
                ));
                doc.push_str(&format!("![{}](./{})\n\n", section.tag, section.file));
            }
            let doc_path = dir.join("walkthrough.md");
            let doc_tmp = dir.join("walkthrough.md.tmp");
            if std::fs::write(&doc_tmp, doc)
                .and_then(|_| std::fs::rename(&doc_tmp, &doc_path))
                .is_err()
            {
                violations.report(
                    Rule::CaptureUnfulfilled.name(),
                    "walkthrough.md",
                    "the walkthrough document could not be written — PNGs \
                     and manifest may exist without the doc (check \
                     captures_root writability)"
                        .to_string(),
                    0,
                );
            }
        }
        // Post-run unfulfilled audit (D6a): every non-landed slot
        // becomes a capture_unfulfilled finding naming the tag
        // and the WHY (renderless apps land here with every slot
        // still Pending — the engine-absence boundary is loud,
        // never a silent pass and never a crash). Runs INSIDE
        // finish so the driver only shuttles one value.
        // R3-1 (queued occurrence disclosure): whatever STILL
        // sits in queued_fires after the final tick is a missed
        // occurrence - observed, never dispatched, never
        // readback. The audit may neither lie NOR omit; each
        // residue entry becomes a capture_unfulfilled finding
        // naming the occurrence's trigger/settle frame (after
        // the stranded sweep, so rescues are already counted).
        // This is the queued half of the promised "misses surface
        // as InFlight/queued findings".
        for &(index, fire_at) in &self.queued_fires {
            let tag = &self.specs[index].tag;
            violations.report(
                Rule::CaptureUnfulfilled.name(),
                tag,
                format!(
                    "capture '{tag}' occurrence triggered (settle due \
                     at frame {fire_at}) never dispatched: the capture \
                     wire stayed occupied until the run ended"
                ),
                fire_at,
            );
        }
        self.audit_unfulfilled(violations, &landed_counts);
        rows
    }

    /// The clear-color tripwire (D5/NG-5) for ONE landed image:
    /// operand is the capture camera's EFFECTIVE clear color
    /// (camera override or the world's `ClearColor` resource),
    /// compared per-pixel as sRGB u8 within tolerance, over the
    /// fraction of pixels matching. Strict
    /// uniformity-to-clear-color, NEVER luma. Returns the judged
    /// status for the manifest (T7-masking: reruns compare with
    /// `tripwire_status` masked, never sorted on it).
    fn judge_one(
        &self,
        world: &World,
        _index: usize,
        image: &Image,
        violations: &mut Violations,
        spec: &CaptureSpec,
    ) -> Option<String> {
        if spec.expect_clear.unwrap_or(false) {
            return Some("opted_out".to_string()); // author's clear moment
        }
        let Some(camera) = self.camera else {
            return None; // camera gone before judge time — the
                         // unfulfilled audit owns the missing-camera story
        };
        let Some(effective) = effective_clear_color(world, camera) else {
            return Some("skipped_no_effective_clear".to_string());
        };
        let Some(mismatch_frac) = clear_mismatch_fraction(image, effective) else {
            return None; // unreadable format — never guessed
        };
        if (1.0 - mismatch_frac) >= CLEAR_TRAP_FRACTION {
            violations.report(
                Rule::CaptureClearTrap.name(),
                &spec.tag,
                format!(
                    "capture '{tag}' is {pct:.1}% uniform and matches the \
                     capture camera's effective clear color (the \
                     render-target-not-rendering trap); if this moment is \
                     a legitimate clear screen, author \
                     expect_clear: true on the capture",
                    tag = spec.tag,
                    pct = 100.0 * (1.0 - mismatch_frac)
                ),
                0,
            );
            return Some("tripped".to_string());
        }
        Some("ok".to_string())
    }

    /// Post-run unfulfilled audit (D6a): every non-landed slot
    /// becomes a capture_unfulfilled finding naming the tag and
    /// the WHY. Runs INSIDE `finish` — renderless apps (where
    /// the engine never dispatched) land here with every slot
    /// still Pending, surfacing the engine-absence boundary
    /// loudly.
    fn audit_unfulfilled(&self, violations: &mut Violations, landed_counts: &[u32]) {
        for index in 0..self.specs.len() {
            let tag = &self.specs[index].tag;
            let landed = landed_counts[index];
            match &self.slots[index] {
                Slot::Unfulfilled(why) if why != "consumed at finish" => {
                    violations.report(
                        Rule::CaptureUnfulfilled.name(),
                        tag,
                        format!("capture '{tag}' was never fulfilled: {why}"),
                        0,
                    );
                }
                Slot::Pending { fire_at } => {
                    // N1 (evidence honesty): a transition capture
                    // that landed at least one occurrence is
                    // FULFILLED — the slot sits in re-armed
                    // watching (D5a asks for one PNG per occurrence
                    // that CAN land; misses surface as InFlight/
                    // queued findings, never as erasure of the
                    // landed evidence). Consult the COUNTS captured
                    // before consumption (R2-1: reading the
                    // evidence vec here post-take saw only
                    // emptiness and LIED about healthy runs).
                    if self.specs[index].on_transition.is_some() && landed > 0 {
                        continue;
                    }
                    let why = match fire_at {
                        Some(f) => format!(
                            "triggered at frame {f} but the run ended before the \
                             request could dispatch (render path or run too \
                             short)"
                        ),
                        None => match self.observed_fires[index] {
                            0 => match &self.watch_errors[index] {
                                Some(err) => format!(
                                    "the on_transition resource was never \
                                     resolvable across the whole run: {err}"
                                ),
                                None => "the on_transition condition was never \
                                      observed before the run ended"
                                    .to_string(),
                            },
                            n => format!(
                                "the on_transition condition was observed {n} \
                                 time(s) but no occurrence landed before the \
                                 run ended (readback raced the run end?)"
                            ),
                        },
                    };
                    violations.report(
                        Rule::CaptureUnfulfilled.name(),
                        tag,
                        format!("capture '{tag}' was never fulfilled: {why}"),
                        0,
                    );
                }
                Slot::InFlight { dispatched_at } => {
                    // Truthful per-occurrence miss (R2-1): names
                    // the dispatched frame of THE missed
                    // occurrence. A stranded-sweep rescue already
                    // moved the slot out of InFlight, so reaching
                    // here means this occurrence's readback
                    // genuinely never arrived.
                    violations.report(
                        Rule::CaptureUnfulfilled.name(),
                        tag,
                        format!(
                            "capture '{tag}' occurrence dispatched at frame \
                             {dispatched_at} did not land before the run ended \
                             (slow GPU readback? render teardown race?)"
                        ),
                        *dispatched_at,
                    );
                }
                _ => {}
            }
        }
    }
}

/// The manifest document (`captures.json`, D6/R1). Sorted by
/// requested frame; header carries expected-vs-landed counts.
#[derive(serde::Serialize)]
struct ManifestDoc {
    expected: u64,
    landed: u64,
    captures: Vec<ManifestRow>,
}

/// One walkthrough-doc section (written at finish):
/// the PNG as persisted on disk, on the authored timeline.
struct WalkthroughSection {
    tag: String,
    file: String,
    requested_frame: u64,
    landed_frame: u64,
    caption: Option<String>,
    tripwire_status: Option<String>,
}

#[derive(serde::Serialize)]
struct ManifestRow {
    tag: String,
    requested_frame: u64,
    landed_frame: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    digest: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    caption: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tripwire_status: Option<String>,
}

/// Compute the requested (authored trigger) frame for a spec.
/// Frame triggers: authored frame + settle. Transition triggers:
/// the OBSERVED fire tick (which the engine records per
/// occurrence); here the settle-adjusted fire is unknown at row
/// time — the row's requested_frame is the dispatch tick of
/// THIS occurrence (multi-fire occurrences disambiguate by
/// dispatch tick; the manifest sorts by it).
fn requested_frame_of(spec: &CaptureSpec, index: usize, dispatched_at: u64) -> u64 {
    let _ = index;
    if let Some(frame) = spec.frame {
        frame + spec.settle_frames.unwrap_or(0)
    } else {
        // Transition occurrence: the dispatch tick IS the
        // requested frame for this occurrence (the fire tick
        // minus settle was earlier; dispatch is what the author
        // can correlate with the storyboard).
        dispatched_at
    }
}

/// Select the capture camera source (R2). Exactly-one rule:
/// - one game camera total ⇒ that one;
/// - else among window-targeting cameras, the highest `order`;
///   ties at the top ⇒ Err naming the candidates (never a guess).
/// - zero cameras ⇒ Err naming the emptiness.
fn select_capture_camera(world: &World) -> Result<Entity, String> {
    use bevy_ecs::query::QueryState;
    // All game cameras (harness clones excluded by marker), via
    // the read-only QueryState (the game_camera2d_exists
    // precedent in the liveness rig).
    let candidates: Vec<(Entity, &Camera, &RenderTarget)> =
        QueryState::<(Entity, &Camera, &RenderTarget), Without<HarnessInjected>>::try_new(world)
            .map(|mut q| q.iter(world).collect::<Vec<_>>())
            .unwrap_or_default();
    if candidates.is_empty() {
        return Err(
            "no game camera exists to capture from (the scenario authors \
             a walkthrough capture but the app has no camera)"
                .to_string(),
        );
    }
    if candidates.len() == 1 {
        return Ok(candidates[0].0);
    }
    // Window-targeting candidates (Primary or an explicit window
    // entity — headless-test apps may have neither, in which
    // case the error below keeps the author informed; a lone
    // camera on its own image was already accepted above).
    let primaries: Vec<(Entity, &Camera, &RenderTarget)> = candidates
        .iter()
        .filter(|(_, _, target)| matches!(target, RenderTarget::Window(_)))
        .copied()
        .collect();
    if primaries.is_empty() {
        return Err(format!(
            "{} cameras exist but none targets a window — the capture \
             camera contract needs a window camera to clone (candidates: \
             {})",
            candidates.len(),
            candidates
                .iter()
                .map(|(e, c, _)| format!("{}(order {})", e.index(), c.order))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let max_order = primaries.iter().map(|(_, c, _)| c.order).max().unwrap();
    let top: Vec<(Entity, &Camera, &RenderTarget)> = primaries
        .iter()
        .filter(|(_, c, _)| c.order == max_order)
        .copied()
        .collect();
    if top.len() == 1 {
        return Ok(top[0].0);
    }
    Err(format!(
        "camera selection is ambiguous: {n} cameras tie at order {max_order} on the \
         primary window (candidates: {cands}) — make the intended view's order unique",
        n = top.len(),
        cands = top
            .iter()
            .map(|(e, c, _)| format!("{}(order {})", e.index(), c.order))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// Render a reflected value as comparable text (transition edge
/// detection; uses Debug reflection, stable within a run).
fn render_reflect_value(value: &dyn bevy_reflect::PartialReflect) -> String {
    format!("{value:?}")
}

/// Fraction of pixels that do NOT match the effective clear
/// color (within tolerance). None if the image is unreadable
/// (unexpected format — Bgra readbacks convert; other formats
/// are skipped honestly, never guessed).
fn clear_mismatch_fraction(image: &Image, clear: [u8; 4]) -> Option<f64> {
    let data = image.data.as_deref()?;
    let (w, h) = (image.width(), image.height());
    if w == 0 || h == 0 || data.len() < (w as usize * h as usize * 4) {
        return None;
    }
    let mut mismatches = 0u64;
    let total = w as u64 * h as u64;
    for px in data.as_chunks::<4>().0 {
        let close = (px[0] as i32 - clear[0] as i32).abs() <= CLEAR_COLOR_TOLERANCE
            && (px[1] as i32 - clear[1] as i32).abs() <= CLEAR_COLOR_TOLERANCE
            && (px[2] as i32 - clear[2] as i32).abs() <= CLEAR_COLOR_TOLERANCE;
        if !close {
            mismatches += 1;
        }
    }
    Some(mismatches as f64 / total as f64)
}

/// The capture camera's EFFECTIVE clear color (NG-5): the
/// camera's own override, else the world's `ClearColor`
/// resource. Returned as sRGB u8 RGBA. None when undefined
/// (`ClearColorConfig::None`, no camera, no resource) — the
/// tripwire operand must be well-defined or skipped.
fn effective_clear_color(world: &World, camera: Entity) -> Option<[u8; 4]> {
    use bevy_color::ColorToPacked;
    let cam = world.get::<Camera>(camera)?;
    let out = match cam.clear_color {
        ClearColorConfig::Custom(color) => {
            let [r, g, b, _] = color.to_srgba().to_u8_array();
            Some([r, g, b, 255])
        }
        ClearColorConfig::None => None, // no clear ⇒ trap undefined
        ClearColorConfig::Default => match world.get_resource::<ClearColor>() {
            Some(cc) => {
                let [r, g, b, _] = cc.0.to_srgba().to_u8_array();
                Some([r, g, b, 255])
            }
            None => None,
        },
    };
    out
}

/// Encode a bevy `Image` (Rgba8-family) as PNG at `path`,
/// ATOMICALLY (temp + rename in the same directory).
fn encode_png(image: &Image, path: &Path) -> Result<(), String> {
    use image::ImageFormat;
    let dynamic = image
        .clone()
        .try_into_dynamic()
        .map_err(|e| {
            format!(
                "readback could not convert to an encodable image: {e:?} \
                 (capture format: {:?})",
                image.texture_descriptor.format
            )
        })?
        .to_rgba8();
    let tmp = path.with_extension("png.tmp");
    {
        let file = std::fs::File::create(&tmp)
            .map_err(|e| format!("could not create temp file {}: {e}", tmp.display()))?;
        let mut writer = std::io::BufWriter::new(file);
        dynamic
            .write_to(&mut writer, ImageFormat::Png)
            .map_err(|e| format!("PNG encode failed: {e}"))?;
        use std::io::Write;
        writer
            .flush()
            .map_err(|e| format!("PNG write failed: {e}"))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not publish {}: {e}", path.display())
    })
}

/// Directory-safe slug for the scenario name (path separators
/// and surprises stripped; empty falls back).
fn sanitize_dir_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "unnamed".to_string()
    } else {
        cleaned
    }
}
