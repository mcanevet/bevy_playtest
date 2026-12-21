//! Measured entity-to-pixel projection twins (RED-first): the
//! `entities_on_screen` report field - each interactive-world
//! sprite/text/mesh entity's screen-space center and AABB rect in
//! PHYSICAL pixels of the chosen camera, the 2D-world counterpart
//! to `ui_surface`'s declared-widget enumeration (mirrors
//! bevy_mcp_harness's screen-position feature).
//!
//! RED status: the dump does not exist yet, so every twin below
//! reads the report's serialized JSON and asserts the
//! `entities_on_screen` key IS there with the contracted shape.
//! Today each twin fails with "entities_on_screen missing" -
//! absence-of-field RED, the right reason (the dump is not
//! implemented). The GREEN commit turns them all; they then stay
//! forever as regression pins.
//!
//! Twin methodology (docs/reference/judgement-litmus-fixture.md);
//! every expected pixel value below is HAND-COMPUTED from the
//! vendored bevy 0.20.1 sources (formulas cited per twin), never
//! derived from the implementation:
//!
//! - T-EOS-1: application pin. Camera2d at identity, window
//!   1280x720 scale 1.0 (headless default resolution,
//!   WindowResolution::default, bevy_window-0.20.1 window.rs:910).
//!   OrthographicProjection::default_2d half-extents 640x360 =>
//!   NDC = world/640|360; world_to_viewport_core
//!   (bevy_camera-0.20.1 camera.rs:540) then flips Y and maps
//!   NDC->LOGICAL viewport coords, then physical = logical *
//!   scale_factor (RenderTargetInfo.scale_factor,
//!   bevy_camera-0.20.1 camera.rs:198). With scale 1.0 and no
//!   viewport offset, physical = logical.
//!   (Sprite's Aabb is centered: Anchor::default == Anchor::CENTER
//!   == Vec2::ZERO halves the custom_size for half_extents,
//!   bevy_sprite-0.20.1 lib.rs:172-176). Sprite Player
//!   custom_size 40x30 at (100, 50) - center
//!   = (640+100, 360-50) = (740, 310), rect = center +-
//!   (20, 15) = [720,295]..[760,325]. Sprite Ghost custom_size
//!   40x30 at (-640, 360) - center = (0, 0), rect =
//!   [-20,-15]..[20,15].
//! - T-EOS-2: camera-correction pin (viewport offset + logical->
//!   physical scaling). Camera with Viewport{physical_position
//!   (160,90), physical_size 960x540} plus an Image render target
//!   (1280x720 - the viewport must fit ENTIRELY inside the
//!   target or `Viewport::clamp_to_size` (bevy_camera-0.20.1
//!   camera.rs:92-107) cuts it, changing the geometry) with
//!   scale_factor 2.0 (ImageRenderTarget.scale_factor,
//!   bevy_camera-0.20.1 camera.rs:986; camera_system honors it
//!   via get_render_target_info, bevy_render-0.20.1
//!   camera.rs:292-302). Projection updates to the LOGICAL size
//!   480x270 => half-extents 240x135. Entity at (100, 50) - ndc
//!   = (100/240, 50/135) = (0.4166667, 0.3703704), logical =
//!   ((ndc+1)/2)*(480,270) + (160,90)/2 = (340+80, 85+45) =
//!   (420, 130), physical = logical * 2.0 = (840, 260). Corners
//!   (120,65)/(80,35)/... map to the physical rect
//!   [800,230]..[880,290]. Dropping the scale multiply OR
//!   mis-handling the viewport origin turns this twin RED.
//! - T-EOS-3: determinism pin - two identical runs byte-equal.
//! - T-EOS-4 (twin a, absence): no camera => the dump exists with
//!   null geometry fields and a disclosed note - never a silent
//!   empty list, never fabricated pixels.
//! - T-EOS-5 (twin b, absence): the crash-stub report serializes
//!   WITHOUT the key - the field is additive within schema_version 2
//!   and absence pre-capture is the honest shape.
//! - T-EOS-6: cap pin - 262 candidates truncate to the 256 cap
//!   with the exact suppressed count disclosed.
//! - T-EOS-7: harness-probe exclusion - an entity carrying BOTH a
//!   Sprite and the harness's HarnessInjected marker is excluded
//!   (probe entities must not pollute the game roster;
//!   src/injected.rs doctrine).
//! - T-EOS-8: mid-run spawns join (rides the recapture cadence,
//!   same as the ui_surface recapture doctrine).
//! - T-EOS-9: class hint - Sprite vs Text2d vs Mesh2d each report
//!   their kind string.
//! - T-EOS-10: rotated-rect pin (RED). A 45-degree-rotated sprite
//!   exposes the corner-only rect defect: projecting ONLY the
//!   Aabb's min/max corners under-reports the footprint - the
//!   rect is neither tight-to-footprint NOR enclosing-all-corners.
//!   Hand-derived expected rect in the twin's comment table (all
//!   eight Aabb corners projected, min/max taken in screen space);
//!   must FAIL against corner-only projection. The RED reason
//!   applies ONLY to this twin.
//! - T-EOS-11: camera tie-break discrimination pin (passes on the
//!   current tree): two same-order eligible cameras, the LOWER
//!   entity index wins and the arbitration note discloses it -
//!   pins existing behavior, same RED commit per the
//!   RED-then-fixup discipline.
//!
//! Geometry pipeline (reused from ui_surface's camera-correction
//! doctrine, src/discovery/ui_surface.rs:560-590): center/rect
//! are PHYSICAL window pixels; logical viewport coords are
//! multiplied by scale_factor. The twins pin this end to end, so
//! dropping any correction turns them RED.

#[cfg(feature = "takeover")]
mod entities_on_screen_tests {
    use crate::common;

    use bevy::prelude::*;
    use bevy_playtest::run_scenario;
    use bevy_playtest::scenario::Scenario;
    use bevy_utils::default;

    fn scenario(seconds: f64) -> Scenario {
        serde_json::from_str(&format!(
            r#"{{"bot":{{"type":"explorer","seed":42,"passive":true}},"duration_s":{seconds},"tps":60,"invariants":[]}}"#
        ))
        .expect("scenario parses")
    }

    /// App skeleton: DefaultPlugins minus winit (the takeover
    /// rider precedent) with a Camera2d so projection resolves,
    /// and a passive bot; no movers - positions must stay
    /// hand-computable.
    fn app_shell() -> App {
        bevy_playtest::report::__internal::ensure_global_subscriber();
        let mut app = App::new();
        app.add_plugins(
            bevy::DefaultPlugins
                .build()
                .disable::<bevy_winit::WinitPlugin>(),
        );
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
        app
    }

    /// The dump seam: the report's serialized `entities_on_screen`
    /// field. RED today: the key is absent, so this returns
    /// `Value::Null` and every twin fails naming the missing dump.
    fn dump_of(report: &bevy_playtest::report::PlaytestReport) -> serde_json::Value {
        let json = serde_json::to_value(report).expect("report serializes");
        json.get("entities_on_screen")
            .cloned()
            .unwrap_or(serde_json::Value::Null)
    }

    fn require_dump(report: &bevy_playtest::report::PlaytestReport) -> serde_json::Value {
        let dump = dump_of(report);
        assert!(
            dump.is_object(),
            "entities_on_screen missing: the entity-pixel dump does not exist yet"
        );
        dump
    }

    fn entries(dump: &serde_json::Value) -> Vec<&serde_json::Value> {
        dump["entities"]
            .as_array()
            .expect("entities is an array")
            .iter()
            .collect()
    }

    fn find_by_name<'a>(dump: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
        entries(dump)
            .into_iter()
            .find(|e| e["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("no entity named {name:?} in the dump: {dump}"))
    }

    fn assert_vec2_eq(got: &serde_json::Value, want: (f64, f64), what: &str) {
        let arr = got
            .as_array()
            .unwrap_or_else(|| panic!("{what} must serialize as [x, y]: {got}"));
        assert_eq!(arr.len(), 2, "{what}: {got}");
        let near = |v: &serde_json::Value, w: f64| (v.as_f64().unwrap() - w).abs() < 1e-3;
        assert!(
            near(&arr[0], want.0) && near(&arr[1], want.1),
            "{what}: got {got}, want [{}, {}]",
            want.0,
            want.1
        );
    }

    fn rect_of(entry: &serde_json::Value) -> &serde_json::Value {
        entry.get("rect").unwrap_or(&serde_json::Value::Null)
    }

    // T-EOS-1: application pin - named sprites at known world
    // transforms and a known camera must produce the exact
    // HAND-COMPUTED physical-pixel center/rect pair.
    #[test]
    fn named_sprites_project_to_hand_computed_pixels() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn((
                Name::new("Player"),
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(100., 50., 0.),
            ));
            commands.spawn((
                Name::new("Ghost"),
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(-640., 360., 0.),
            ));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        crate::golden::check(
            "entities_on_screen__named_sprites_project_to_hand_computed_pixels",
            &report,
        );
        let dump = require_dump(&report);

        // Hand-computed (see module docs): camera at identity,
        // 1280x720 scale 1.0, half-extents 640x360.
        //   center = (640+x, 360-y) in physical px
        let player = find_by_name(&dump, "Player");
        assert_vec2_eq(&player["center"], (740.0, 310.0), "Player center");
        assert_vec2_eq(&rect_of(player)["min"], (720.0, 295.0), "Player rect.min");
        assert_vec2_eq(&rect_of(player)["max"], (760.0, 325.0), "Player rect.max");

        // Corner of the window (and off-edge min corner: the rect
        // clips past the window but is NOT clamped/clipped here -
        // the dump reports geometry, not culling).
        let ghost = find_by_name(&dump, "Ghost");
        assert_vec2_eq(&ghost["center"], (0.0, 0.0), "Ghost center");
        assert_vec2_eq(&rect_of(ghost)["min"], (-20.0, -15.0), "Ghost rect.min");
        assert_vec2_eq(&rect_of(ghost)["max"], (20.0, 15.0), "Ghost rect.max");

        // Class hint + camera disclosure contract.
        assert_eq!(player["class"].as_str(), Some("sprite"));
        // Camera resolved: the dump says WHICH camera projected.
        assert!(
            dump.get("camera").is_some(),
            "the dump must disclose its camera: {dump}"
        );
    }

    // T-EOS-2: camera-correction pin (all values in the module
    // docs). A camera with a viewport offset AND a scale_factor
    // 2.0 image target must yield the correct PHYSICAL pixels;
    // dropping either correction turns this RED.
    #[test]
    fn viewport_offset_and_scale_factor_corrected_pixels() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(
            bevy_app::Startup,
            |mut commands: Commands, mut images: ResMut<bevy_asset::Assets<bevy_image::Image>>| {
                let image = images.add(bevy_image::Image::new_fill(
                    bevy::render::render_resource::Extent3d {
                        width: 1280,
                        height: 720,
                        ..default()
                    },
                    bevy::render::render_resource::TextureDimension::D2,
                    &[255, 0, 0, 255],
                    bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                    bevy_asset::RenderAssetUsages::default(),
                ));
                commands.spawn((
                    Camera2d,
                    bevy_camera::Camera {
                        // Wins camera arbitration over the shell's
                        // order-0 camera (the dump's documented
                        // lowest-order pick contract).
                        order: -10,
                        viewport: Some(bevy_camera::Viewport {
                            physical_position: bevy_math::UVec2::new(160, 90),
                            physical_size: bevy_math::UVec2::new(960, 540),
                            depth: 0.0..1.0,
                        }),
                        ..default()
                    },
                    bevy_camera::RenderTarget::Image(bevy_camera::ImageRenderTarget {
                        handle: image,
                        scale_factor: 2.0,
                    }),
                ));
                commands.spawn((
                    Name::new("Probe"),
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    Transform::from_xyz(100., 50., 0.),
                ));
            },
        );
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        let probe = find_by_name(&dump, "Probe");
        assert_vec2_eq(&probe["center"], (840.0, 260.0), "Probe center");
        assert_vec2_eq(&rect_of(probe)["min"], (800.0, 230.0), "Probe rect.min");
        assert_vec2_eq(&rect_of(probe)["max"], (880.0, 290.0), "Probe rect.max");
    }

    // T-EOS-3: determinism pin - two identical runs produce
    // BYTE-IDENTICAL serialized dumps (same seed, same world).
    #[test]
    fn two_runs_dump_byte_identical_json() {
        let _slot = common::run_slot();
        let mk = || {
            let mut app = app_shell();
            app.add_systems(bevy_app::Startup, |mut commands: Commands| {
                commands.spawn((
                    Name::new("Player"),
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    Transform::from_xyz(100., 50., 0.),
                ));
                commands.spawn((
                    Name::new("Ghost"),
                    Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                    Transform::from_xyz(-640., 360., 0.),
                ));
            });
            run_scenario(&mut app, &scenario(1.0)).expect("run completes")
        };
        let a = serde_json::to_string(&dump_of(&mk())).expect("serializes");
        let b = serde_json::to_string(&dump_of(&mk())).expect("serializes");
        assert_eq!(a, b, "same-seed runs must dump byte-identical JSON");
    }

    // T-EOS-4 (twin a, absence pin): a world with NO camera still
    // dumps (entities exist) but every geometry field is null and
    // the dump DISCLOSES the missing camera - never a silent
    // empty list, never fabricated pixels.
    #[test]
    fn no_camera_dumps_entries_with_null_geometry_and_note() {
        let _slot = common::run_slot();
        // Shell minus the camera spawn: the full plugin graph
        // (sprites/layout/a11y) but zero cameras.
        bevy_playtest::report::__internal::ensure_global_subscriber();
        let mut app = App::new();
        app.add_plugins(
            bevy::DefaultPlugins
                .build()
                .disable::<bevy_winit::WinitPlugin>(),
        );
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn((
                Name::new("Player"),
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(100., 50., 0.),
            ));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        let player = find_by_name(&dump, "Player");
        assert!(
            player["center"].is_null(),
            "no camera => center must be null, got {player}"
        );
        assert!(
            rect_of(player).is_null(),
            "no camera => rect must be null, got {player}"
        );
        assert!(
            dump["notes"]
                .as_array()
                .expect("notes array")
                .iter()
                .any(|n| n.as_str().is_some_and(|n| n.contains("no camera"))),
            "the dump must disclose WHY geometry is null: {dump}"
        );
        // The camera slot is honestly absent.
        assert!(
            dump["camera"].is_null(),
            "no camera => camera slot must be null, got {dump}"
        );
    }

    // T-EOS-5 (twin b, absence pin): the crash-stub report
    // (crashed_empty) serializes WITHOUT the key - the field is
    // additive within schema_version 2 and absence pre-capture
    // is the honest shape.
    #[test]
    fn crash_stub_report_has_no_entities_on_screen_key() {
        let stub = bevy_playtest::report::PlaytestReport::crashed_empty();
        let json = serde_json::to_value(&stub).expect("stub serializes");
        assert!(
            json.get("entities_on_screen").is_none(),
            "crash stub must not carry entities_on_screen: {json}"
        );
    }

    // T-EOS-6: cap pin - past the candidate cap the dump
    // truncates AT the cap, the exact suppressed count is a
    // first-class field, and the suppression is DISCLOSED -
    // never silent.
    #[test]
    fn past_cap_truncates_with_disclosed_count() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            for i in 0..262 {
                commands.spawn((
                    Name::new(format!("Bulk{i}")),
                    Sprite::from_color(Color::WHITE, Vec2::new(4., 4.)),
                    Transform::from_xyz(i as f32, 0., 0.),
                ));
            }
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        assert_eq!(
            entries(&dump).len(),
            256,
            "the dump must truncate AT the cap"
        );
        assert_eq!(
            dump["truncated"].as_u64(),
            Some(6),
            "exact suppressed count: 262 candidates - 256 cap"
        );
        assert_eq!(
            dump["complete"].as_bool(),
            Some(false),
            "a truncated dump admits it is partial"
        );
        assert!(
            dump["notes"]
                .as_array()
                .expect("notes array")
                .iter()
                .any(|n| n.as_str().is_some_and(|n| n.contains("truncated"))),
            "suppression must be disclosed, never silent: {dump}"
        );
    }

    // T-EOS-7: harness-probe exclusion - an entity carrying both
    // a Sprite and the harness's HarnessInjected marker is NOT a
    // game entity; it must be excluded from the roster (probe
    // cameras/images are excluded the same way; the digest's
    // Without<HarnessInjected> doctrine, src/injected.rs).
    #[test]
    fn harness_injected_sprite_entity_is_excluded() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn((
                Name::new("Player"),
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(100., 50., 0.),
            ));
            // A harness-injected SPRITE-like entity: e.g. a probe
            // marker avatar. Must not appear in the dump.
            commands.spawn((
                Name::new("ProbeAvatar"),
                Sprite::from_color(Color::WHITE, Vec2::new(8., 8.)),
                Transform::from_xyz(0., 0., 0.),
                bevy_playtest::report::__internal::HarnessInjected,
            ));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        let names: Vec<&str> = entries(&dump)
            .into_iter()
            .filter_map(|e| e["name"].as_str())
            .collect();
        assert!(
            !names.contains(&"ProbeAvatar"),
            "harness-injected sprites must be excluded: {dump}"
        );
        assert!(names.contains(&"Player"), "game sprite must remain");
    }

    // T-EOS-8: mid-run spawns join the dump - the capture rides
    // the ui_surface recapture cadence (~2x/sec), so an entity
    // spawned at frame 40 must be in the LATEST snapshot.
    #[test]
    fn mid_run_spawn_joins_the_dump() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        #[derive(Resource, Default)]
        struct LateSpawn {
            done: bool,
        }
        app.init_resource::<LateSpawn>();
        app.add_systems(
            bevy_app::Update,
            |mut commands: Commands,
             mut late: ResMut<LateSpawn>,
             run_state: Option<Res<bevy_playtest::report::__internal::RunState>>| {
                if late.done {
                    return;
                }
                let Some(frame) = run_state.map(|s| s.frame) else {
                    return;
                };
                if frame >= 40 {
                    commands.spawn((
                        Name::new("Latecomer"),
                        Sprite::from_color(Color::WHITE, Vec2::new(10., 10.)),
                        Transform::from_xyz(0., 0., 0.),
                    ));
                    late.done = true;
                }
            },
        );
        let report = run_scenario(&mut app, &scenario(2.0)).expect("run completes");
        let dump = require_dump(&report);
        find_by_name(&dump, "Latecomer");
    }

    // T-EOS-9: class hint - each candidate kind reports its
    // class string; the priority order is fixed (mesh3d >
    // sprite > text2d > mesh2d - `SpriteMeshPlugin` injects a
    // `Mesh2d` quad into every Sprite, so a real Sprite must not
    // be misclassified as its quad, bevy_sprite_render-0.20.1
    // sprite_mesh/mod.rs:59-78).
    #[test]
    fn class_hint_distinguishes_sprite_text2d_mesh2d() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(
            bevy_app::Startup,
            |mut commands: Commands, mut meshes: ResMut<bevy_asset::Assets<bevy_mesh::Mesh>>| {
                commands.spawn((
                    Name::new("PlainSprite"),
                    Sprite::from_color(Color::WHITE, Vec2::new(10., 10.)),
                    Transform::from_xyz(0., 0., 0.),
                ));
                commands.spawn((
                    Name::new("Label"),
                    Text2d::new("hi"),
                    Transform::from_xyz(20., 0., 0.),
                ));
                let circle = meshes.add(Circle::new(5.));
                commands.spawn((
                    Name::new("Ball"),
                    bevy_mesh::Mesh2d(circle),
                    Transform::from_xyz(40., 0., 0.),
                ));
            },
        );
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        assert_eq!(
            find_by_name(&dump, "PlainSprite")["class"].as_str(),
            Some("sprite")
        );
        assert_eq!(
            find_by_name(&dump, "Label")["class"].as_str(),
            Some("text2d")
        );
        assert_eq!(
            find_by_name(&dump, "Ball")["class"].as_str(),
            Some("mesh2d")
        );
    }

    // T-EOS-10: rotated-rect pin (RED). A 45-degree-rotated sprite
    // makes the corner-only rect defect observable: the sprite's
    // Aabb half-extents are axis-aligned LOCAL (20, 15, 0), but
    // the GlobalTransform rotates the sprite's world footprint to
    // the diagonals - so projecting ONLY the Aabb's min/max corners
    // yields a rect that is neither tight-to-footprint NOR
    // enclosing-all-corners.
    //
    // Hand derivation (Camera2d identity, 1280x720 scale 1.0,
    // half-extents 640x360; px = (640+x, 360-y), rotation about
    // center at (200, 80)): sprite custom_size 40x30 rotated 45
    // deg. World-space corners (rotation by 45 deg maps
    // (u, v) -> (u*cos45 - v*sin45, u*sin45 + v*cos45),
    // cos45 = sin45 = 0.7071068):
    //   local (+-20, +-15, 0) corners:
    //     (+20,+15): (0.7071*20 - 0.7071*15, 0.7071*20 + 0.7071*15)
    //              = (3.5355, 24.7487)
    //     (+20,-15): (24.7487, 3.5355)
    //     (-20,+15): (-24.7487, -3.5355)
    //     (-20,-15): (-3.5355, -24.7487)
    //   world corners = (200, 80) + those:
    //     (203.5355, 104.7487), (224.7487, 83.5355),
    //     (175.2513, 76.4645), (196.4645, 55.2513)
    //   The Aabb is a rigid cuboid; the TRANSFORMED corners are
    //   these four (plus z=0 on all, so all 8 Aabb corners project
    //   onto these 4 screen points).
    //   Screen px = (640 + x, 360 - y):
    //     (843.5355, 255.2513), (864.7487, 276.4645),
    //     (815.2513, 283.5355), (836.4645, 304.7487)
    //   All-corners rect = min/max over those:
    //     min = (815.2513, 255.2513), max = (864.7487, 304.7487)
    //   (exact s = sqrt(2)/2: 200 +/- 35*sqrt(2)/2, see below for
    //   closed form)
    //
    // Corner-only projection (the DEFECT, the reason this twin is
    // RED): the implementation projects the Aabb's min/max
    // corners through the GlobalTransform, i.e. rotate(-20,-15)
    // = (-3.5355, -24.7487) -> px (836.4645, 255.2513) and
    // rotate(+20,+15) = (+3.5355, +24.7487) -> px (843.5355,
    // 304.7487), yielding rect (836.4645, 255.2513)..
    // (843.5355, 304.7487) - which EXCLUDES the projected world
    // corners (864.7487, 276.4645) and (815.2513, 283.5355): a
    // rect neither enclosing the footprint nor tight.
    //
    // ASSERTIONS: the rect must CONTAIN all four projected world
    // corners (enclosure) and equal the all-corners min/max
    // (tightness). Corner-only projection fails BOTH: its rect is
    // [(640+175.2513), (360-104.7487)]..[(640+224.7487),
    // (360-76.4645)] = (815.2513, 255.2513)..(864.7487, 283.5355)
    // - which EXCLUDES the projected corner (836.4645, 304.7487).
    #[test]
    fn rotated_sprite_rect_encloses_all_projected_corners() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn((
                Name::new("DiagSprite"),
                Sprite::from_color(Color::WHITE, Vec2::new(40., 30.)),
                Transform::from_xyz(200., 80., 0.)
                    .with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_4)),
            ));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);
        let diag = find_by_name(&dump, "DiagSprite");
        let rect = rect_of(diag);

        // The four projected world corners (hand-derived above;
        // 35*sqrt(2)/2 = 24.7487 with the closed form in the
        // comment table). The rect must CONTAIN every one.
        let corners = [
            (843.5355, 255.2513),
            (864.7487, 276.4645),
            (815.2513, 283.5355),
            (836.4645, 304.7487),
        ];
        let rmin = (
            rect["min"][0].as_f64().unwrap(),
            rect["min"][1].as_f64().unwrap(),
        );
        let rmax = (
            rect["max"][0].as_f64().unwrap(),
            rect["max"][1].as_f64().unwrap(),
        );
        for (cx, cy) in corners {
            assert!(
                cx >= rmin.0 - 1e-3 && cx <= rmax.0 + 1e-3,
                "rect must enclose projected corner ({cx}, {cy}): {rect}"
            );
            assert!(
                cy >= rmin.1 - 1e-3 && cy <= rmax.1 + 1e-3,
                "rect must enclose projected corner ({cx}, {cy}): {rect}"
            );
        }

        // Tightness: the rect EQUALS the all-corners min/max.
        assert_vec2_eq(
            &rect["min"],
            (815.2513, 255.2513),
            "DiagSprite rect.min (all-corners)",
        );
        assert_vec2_eq(
            &rect["max"],
            (864.7487, 304.7487),
            "DiagSprite rect.max (all-corners)",
        );
    }

    // T-EOS-11: camera tie-break discrimination pin (passes on the
    // current tree - pins existing behavior; the RED reason applies
    // only to T-EOS-10). Three same-order eligible cameras: the
    // LOWER entity index must win (the documented tie-break,
    // src/discovery/entities_on_screen.rs camera-pick rule), and
    // the arbitration note must disclose that more than one
    // camera was eligible.
    #[test]
    fn camera_tie_break_prefers_lowest_entity_index_and_discloses() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(
            bevy_app::Startup,
            |mut commands: Commands, mut images: ResMut<bevy_asset::Assets<bevy_image::Image>>| {
                // Both cameras: same order (0, same as the shell
                // camera - THREE same-order eligible cameras),
                // distinct targets so both stay resolvable.
                let image = images.add(bevy_image::Image::new_fill(
                    bevy::render::render_resource::Extent3d {
                        width: 1280,
                        height: 720,
                        ..default()
                    },
                    bevy::render::render_resource::TextureDimension::D2,
                    &[255, 0, 0, 255],
                    bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                    bevy_asset::RenderAssetUsages::default(),
                ));
                commands.spawn((
                    Camera2d,
                    bevy_camera::Camera { ..default() },
                    bevy_camera::RenderTarget::Image(bevy_camera::ImageRenderTarget {
                        handle: image.clone(),
                        scale_factor: 1.0,
                    }),
                ));
                commands.spawn((
                    Camera2d,
                    bevy_camera::Camera { ..default() },
                    bevy_camera::RenderTarget::Image(bevy_camera::ImageRenderTarget {
                        handle: image,
                        scale_factor: 1.0,
                    }),
                ));
                commands.spawn((
                    Name::new("Marker"),
                    Sprite::from_color(Color::WHITE, Vec2::new(10., 10.)),
                    Transform::from_xyz(0., 0., 0.),
                ));
            },
        );
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        // Tie-break: among the THREE same-order eligible cameras
        // (the shell camera from app_shell's own Startup plus the
        // two spawned here), the lowest entity INDEX must win -
        // the documented camera-pick tie-break.
        let picked = dump["camera"].as_u64().expect("dump discloses its camera");
        let notes = dump["notes"].as_array().expect("notes array");
        assert!(
            notes
                .iter()
                .any(|n| { n.as_str().unwrap_or("").contains("camera arbitration") }),
            "the arbitration note must disclose multiple eligible cameras: {dump}"
        );
        // Discrimination (round-2 review: assert_ne! against the
        // first Startup camera only excluded the middle pick - a
        // tie-break flipped to pick the OTHER higher-index camera
        // survived). Compare in matched units and against the
        // CONTRACT, not an assumed identity: all three cameras
        // share order 0, so the documented tie-break
        // (src/discovery/entities_on_screen.rs: ascending
        // EntityIndex) must pick whichever eligible camera holds
        // the LOWEST EntityIndex. Startup command queues apply in
        // nondeterministic order under the multithreaded
        // executor, so spawn order does NOT imply index order -
        // derive the minimum from the world itself. The picked id
        // is `Entity::to_bits` (bevy_ecs-0.20.1 mod.rs:633-637),
        // so compare bits against bits. Only the true
        // lowest-index pick passes; a flip to middle, highest, or
        // any other permutation fails.
        let lowest = lowest_index_camera_bits(&mut app);
        assert_eq!(
            picked, lowest,
            "tie-break must pick the lowest-EntityIndex eligible camera, \
             picked {picked}, lowest {lowest}"
        );
    }

    fn lowest_index_camera_bits(app: &mut App) -> u64 {
        let mut cameras = bevy_ecs::prelude::QueryState::<
            bevy_ecs::prelude::Entity,
            bevy_ecs::prelude::With<bevy_camera::Camera2d>,
        >::try_new(app.world_mut())
        .expect("camera query state");
        cameras
            .iter(app.world())
            .min_by_key(|e| e.index())
            .unwrap_or_else(|| panic!("expected eligible cameras"))
            .to_bits()
    }
}
