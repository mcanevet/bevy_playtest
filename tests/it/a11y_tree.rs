//! Measured accessibility-tree twins (RED-first, memo
//! `.local/a11y_tree_probe.md` sections 3+5): an informational
//! dump of the game's accessibility TREE (roles, labels, hierarchy,
//! rects) attached to the report as the additive `a11y_tree`
//! field - the MEASURED counterpart to `ui_surface`'s declared
//! enumeration, mirroring what a platform screen reader would
//! receive.
//!
//! RED status (litmus-first, the issue_db shim precedent): the
//! dump does not exist yet, so every twin below reads the report
//!'s serialized JSON and asserts the `a11y_tree` key IS there with
//! the contracted shape. Today each twin fails with "a11y_tree
//! missing" - absence-of-field RED, the right reason (the dump is
//! not implemented). The GREEN commit turns them all; they then
//! stay forever as regression pins.
//!
//! Twin methodology (docs/reference/judgement-litmus-fixture.md):
//! each pin is named with the mutation it kills:
//! - T-A11Y-1: authored payload + role string
//!   (kills: wrong Debug-format role, dropped properties)
//! - T-A11Y-2: bevy's IMMEDIATE-PARENT rule — a node below a
//!   non-a11y immediate parent re-attaches at window level, an
//!   all-a11y chain keeps its depth (kills: nearest-a11y-ancestor
//!   chaining, a restructured tree; invented hierarchy)
//! - T-A11Y-3: rect parity with ui_surface's geometry for the
//!   same entity (kills: reinterpreting accesskit's node-local
//!   bounds instead of window space)
//! - T-A11Y-4 (twin a, parity pin): a HIDDEN button is still
//!   dumped, mirroring bevy_winit's unfiltered adapter (kills:
//!   visibility-filtered dump diverging from the platform tree)
//! - T-A11Y-5 (twin b, honesty pin): bespoke UI with no
//!   AccessibilityNodes dumps count-0 WITH a note (kills:
//!   synthesizing nodes for declared-but-nodeless interactables)
//! - T-A11Y-6: past the node cap the dump truncates and the
//!   suppression is DISCLOSED (kills: silent truncation; also
//!   pins `complete: false` partial-dump semantics)
//! - T-A11Y-7: mid-run nodes join the dump (kills: tick-0-only
//!   capture; pins the recapture-boundary cadence)
//! - T-A11Y-8: inherited-hidden nodes (ancestor hidden, own flag
//!   Visible) still dump and fire the disclosure note off the
//!   INHERITED flag (kills: note keyed only on own-Visibility)
//! - T-A11Y-9: a malformed ChildOf cycle cannot hang or overflow
//!   the depth walk (kills: unvisited-set hop counters)

#[cfg(feature = "takeover")]
mod a11y_tests {
    use crate::common;

    use bevy::prelude::*;
    use bevy_a11y::AccessibilityNode;
    use bevy_playtest::run_scenario;
    use bevy_playtest::scenario::Scenario;
    use bevy_utils::default;

    fn scenario(seconds: f64) -> Scenario {
        serde_json::from_str(&format!(
            r#"{{"bot":{{"type":"explorer","seed":42,"passive":true}},"duration_s":{seconds},"tps":60,"invariants":[]}}"#
        ))
        .expect("scenario parses")
    }

    /// App skeleton: DefaultPlugins minus winit (the bot_seam
    /// bootstrap) plus a mover so frozen_world cannot distract,
    /// a Camera2d so UI geometry resolves, and an empty raw
    /// surface so the scripted bot cannot mutate anything.
    fn app_shell() -> App {
        let mut app = App::new();
        app.add_plugins(
            bevy::DefaultPlugins
                .build()
                .disable::<bevy_winit::WinitPlugin>(),
        );
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
        app.add_systems(bevy_app::Update, |mut q: Query<&mut Transform>| {
            for mut t in q.iter_mut() {
                t.translation.x += 0.05;
            }
        });
        app
    }

    /// The dump seam: the report's serialized `a11y_tree` field.
    /// RED today: the key is absent, so this returns `Value::Null`
    /// and every twin fails naming the missing dump.
    fn dump_of(report: &bevy_playtest::state::PlaytestReport) -> serde_json::Value {
        let json = serde_json::to_value(report).expect("report serializes");
        json.get("a11y_tree")
            .cloned()
            .unwrap_or(serde_json::Value::Null)
    }

    fn require_dump(report: &bevy_playtest::state::PlaytestReport) -> serde_json::Value {
        let dump = dump_of(report);
        assert!(
            dump.is_object(),
            "a11y_tree missing: the accessibility-tree dump does not exist yet"
        );
        dump
    }

    fn nodes(dump: &serde_json::Value) -> Vec<&serde_json::Value> {
        dump["nodes"]
            .as_array()
            .expect("nodes is an array")
            .iter()
            .collect()
    }

    fn find_by_role<'a>(dump: &'a serde_json::Value, role: &str) -> &'a serde_json::Value {
        nodes(dump)
            .into_iter()
            .find(|n| n["role"].as_str() == Some(role))
            .unwrap_or_else(|| panic!("no node with role {role:?} in the dump: {dump}"))
    }

    fn rect_of(node: &serde_json::Value) -> serde_json::Value {
        node.get("rect").cloned().unwrap_or(serde_json::Value::Null)
    }

    // T-A11Y-1: authored payload + role string.
    #[test]
    fn authored_node_dumps_role_label_description_toggled() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            let mut node = accesskit::Node::new(accesskit::Role::Button);
            node.set_label("Deploy");
            node.set_description("Launches the drone");
            node.set_toggled(accesskit::Toggled::True);
            commands.spawn(AccessibilityNode::from(node));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        crate::golden::check(
            "a11y_tree__authored_node_dumps_role_label_description_toggled",
            &report,
        );
        let dump = require_dump(&report);

        let hit = find_by_role(&dump, "Button");
        assert_eq!(hit["label"].as_str(), Some("Deploy"));
        assert_eq!(hit["description"].as_str(), Some("Launches the drone"));
        assert_eq!(hit["toggled"].as_str(), Some("True"));
        // No AccessibilityNode-carrying ancestor: a root at depth 0.
        assert!(hit["parent"].is_null(), "authored root has no a11y parent");
        assert_eq!(hit["depth"].as_u64(), Some(0));
        assert_eq!(dump["roots"].as_u64(), Some(1));
        assert_eq!(dump["depth_max"].as_u64(), Some(0));
        // Nothing was truncated: the dump claims completeness.
        assert_eq!(dump["complete"].as_bool(), Some(true));
    }

    // T-A11Y-2: bevy's platform-tree rule (bevy_a11y's doc
    // + bevy_winit's adapter): a node's parent is its IMMEDIATE
    // parent IF that parent carries AccessibilityNode, else the
    // node is an immediate child of the primary window. A
    // dialog(a11y) -> inert Node -> button(a11y) topology therefore
    // dumps the button at WINDOW level (parent null, depth 0),
    // exactly as a screen reader would see it - NOT re-attached to
    // the dialog.
    #[test]
    fn immediate_parent_rule_no_invented_hierarchy() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            let root = commands
                .spawn(AccessibilityNode::from(accesskit::Node::new(
                    accesskit::Role::Dialog,
                )))
                .id();
            // A NON-a11y middle layer: under bevy's rule the leaf
            // does NOT re-attach to the dialog - it becomes an
            // immediate child of the primary window.
            let inert = commands.spawn(ChildOf(root)).id();
            let _leaf = commands.spawn((
                AccessibilityNode::from(accesskit::Node::new(accesskit::Role::Button)),
                ChildOf(inert),
            ));
            // Deep chain that IS all-a11y: depth follows hops.
            let leaf2 = commands
                .spawn((
                    AccessibilityNode::from(accesskit::Node::new(accesskit::Role::CheckBox)),
                    ChildOf(root),
                ))
                .id();
            let _grandchild = commands.spawn((
                AccessibilityNode::from(accesskit::Node::new(accesskit::Role::Alert)),
                ChildOf(leaf2),
            ));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        let dialog = find_by_role(&dump, "Dialog");
        let button = find_by_role(&dump, "Button");
        let checkbox = find_by_role(&dump, "CheckBox");
        let alert = find_by_role(&dump, "Alert");
        assert_eq!(dialog["depth"].as_u64(), Some(0));
        assert_eq!(
            button["parent"], serde_json::Value::Null,
            "button below a non-a11y parent re-attaches at window level, \n             exactly as a screen reader would see it"
        );
        assert_eq!(
            button["depth"].as_u64(),
            Some(0),
            "window re-attachment means depth 0"
        );
        assert_eq!(dialog["child_count"].as_u64(), Some(1));
        assert_eq!(button["child_count"].as_u64(), Some(0));
        // The all-a11y chain keeps its depth.
        assert_eq!(checkbox["depth"].as_u64(), Some(1));
        assert_eq!(checkbox["parent"], dialog["entity"]);
        assert_eq!(alert["depth"].as_u64(), Some(2));
        assert_eq!(alert["parent"], checkbox["entity"]);
        assert_eq!(checkbox["child_count"].as_u64(), Some(1));
        // Dialog + button at window level + leaf2 chain root.
        assert_eq!(dump["roots"].as_u64(), Some(2));
        assert_eq!(dump["depth_max"].as_u64(), Some(2));
    }

    // T-A11Y-3: rect parity with ui_surface's geometry for the
    // same entity - the dump must REUSE the window-space
    // target-camera computation, not accesskit's node-local
    // centered bounds (which are parent-relative, not window).
    #[test]
    fn rect_parities_with_ui_surface_geometry() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn((
                Node {
                    width: Val::Px(200.),
                    height: Val::Px(80.),
                    position_type: PositionType::Absolute,
                    left: Val::Px(100.),
                    top: Val::Px(50.),
                    ..default()
                },
                bevy_ui_widgets::Button,
            ));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        let hit = find_by_role(&dump, "Button");
        let a11y_rect = rect_of(hit);
        assert!(
            a11y_rect.is_object(),
            "a laid-out node's rect must resolve: {a11y_rect}"
        );

        // Rect serializes Vec2 as [x, y] (bevy_math's array
        // serde): read the pair.
        let min = a11y_rect["min"].as_array().expect("min [x,y]");
        let max = a11y_rect["max"].as_array().expect("max [x,y]");
        let near = |v: &serde_json::Value, want: f64| (v.as_f64().unwrap() - want).abs() < 0.5;
        assert!(near(&min[0], 100.), "got {a11y_rect}");
        assert!(near(&min[1], 50.), "got {a11y_rect}");
        assert!(near(&max[0], 300.), "got {a11y_rect}");
        assert!(near(&max[1], 130.), "got {a11y_rect}");

        // PARITY: the SAME entity's rect in ui_surface (report
        // field, same run) agrees field-for-field.
        let ui_surface = report
            .ui_surface
            .as_ref()
            .expect("ui_surface captured (feature on)")
            .interactables
            .iter()
            .find(|i| {
                matches!(
                    i.role,
                    bevy_playtest::discovery::ui_surface::WidgetRole::Button
                )
            })
            .and_then(|i| i.rect)
            .expect("ui_surface must enumerate the button with geometry");
        assert!(
            near(&min[0], ui_surface.min.x.into())
                && near(&min[1], ui_surface.min.y.into())
                && near(&max[0], ui_surface.max.x.into())
                && near(&max[1], ui_surface.max.y.into()),
            "a11y rect {a11y_rect} must equal ui_surface's {ui_surface:?}"
        );
    }

    // T-A11Y-4 (twin a, parity pin): a HIDDEN button is still
    // dumped. bevy_winit's platform adapter iterates ALL
    // AccessibilityNodes with no visibility filter, so the dump
    // mirrors the platform tree, NOT the interactable path's
    // hidden-node exclusion. Mutation: filtering by
    // InheritedVisibility flips this twin RED.
    #[test]
    fn hidden_button_is_still_dumped() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands.spawn((
                Node {
                    width: Val::Px(60.),
                    height: Val::Px(40.),
                    ..default()
                },
                bevy_ui_widgets::Button,
                Visibility::Hidden,
            ));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");

        // Control: the interactable path excludes the hidden node.
        let surface = report.ui_surface.as_ref().expect("ui_surface captured");
        assert!(
            surface.interactables.is_empty(),
            "control: ui_surface must exclude the hidden node, got {:?}",
            surface.interactables
        );

        // Pin: the dump still carries it, like the platform tree.
        let dump = require_dump(&report);
        find_by_role(&dump, "Button");
        // ...and says so, in the disclosure channel.
        assert!(
            dump["notes"]
                .as_array()
                .expect("notes array")
                .iter()
                .any(|n| n.as_str().is_some_and(|n| n.contains("visibility"))),
            "the dump must disclose that hidden nodes are included: {dump}"
        );
    }

    // T-A11Y-8 (inherited-hidden, review MINOR-3): the most
    // common real-world hiding is an ANCESTOR hidden while the
    // node's own Visibility stays Visible. InheritedVisibility
    // (the same definition ui_surface uses) goes false for the
    // descendant; the dump must still include it (platform tree
    // is unfiltered) AND fire the disclosure note off the
    // INHERITED flag, not the node's own Visibility.
    #[test]
    fn ancestor_hidden_node_still_dumped_with_inherited_note() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            let parent = commands
                .spawn((
                    Node {
                        width: Val::Px(120.),
                        height: Val::Px(60.),
                        ..default()
                    },
                    // Container hidden: descendants go dark via
                    // InheritedVisibility, not their own flags.
                    Visibility::Hidden,
                ))
                .with_children(|p| {
                    p.spawn((
                        Node {
                            width: Val::Px(60.),
                            height: Val::Px(40.),
                            ..default()
                        },
                        bevy_ui_widgets::Button,
                    ));
                })
                .id();
            let _ = parent;
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");

        // Control: ui_surface excludes the inherited-hidden button.
        let surface = report.ui_surface.as_ref().expect("ui_surface captured");
        assert!(
            surface.interactables.is_empty(),
            "control: ui_surface must exclude the inherited-hidden button, got {:?}",
            surface.interactables
        );

        // Pin: the dump still carries the button...
        let dump = require_dump(&report);
        find_by_role(&dump, "Button");
        // ...and the note fires from the INHERITED flag, not just
        // the node's own Visibility::Hidden.
        assert!(
            dump["notes"]
                .as_array()
                .expect("notes array")
                .iter()
                .any(|n| n.as_str().is_some_and(|n| n.contains("visibility"))),
            "inherited-hidden nodes must fire the disclosure note: {dump}"
        );
    }

    // T-A11Y-9 (cycle safety, review MINOR-2): a malformed ChildOf
    // cycle among a11y nodes (constructible only by overwriting
    // the relationship component; bevy's spawn paths cannot make
    // one) must not hang or overflow the depth walk. The dump is
    // allowed to survive with SOME depths; it must simply return.
    // Mutation: removing the depth-loop visited set spins this
    // twin into the u32 overflow (panic) or an unbounded walk.
    #[test]
    fn childof_cycle_does_not_hang_the_dump() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            let a = commands
                .spawn(AccessibilityNode::from(accesskit::Node::new(
                    accesskit::Role::Button,
                )))
                .id();
            let b = commands
                .spawn((
                    AccessibilityNode::from(accesskit::Node::new(accesskit::Role::CheckBox)),
                    ChildOf(a),
                ))
                .id();
            // Overwrite A's relationship AFTER the fact: bevy's
            // builder API cannot create this, but a component
            // overwrite can. Both now claim the other as parent.
            commands.entity(a).insert(ChildOf(b));
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);
        // Both nodes survive the walk; depths are finite.
        find_by_role(&dump, "Button");
        find_by_role(&dump, "CheckBox");
        for node in nodes(&dump) {
            assert!(
                node["depth"].as_u64().is_some(),
                "depth must resolve to a finite number: {node}"
            );
        }
    }

    // T-A11Y-5 (twin b, honesty pin): bespoke UI (plain Node+Text,
    // no widget markers, no Label) carries ZERO AccessibilityNodes
    // (widget::Text's #[require] list has none; the Label systems
    // react only to an authored Label marker). The dump must
    // report count 0 WITH a note - it never invents declarations
    // for interactables bevy itself does not consider accessible.
    // Mutation: synthesizing nodes for observed/Pickable
    // interactables flips this twin RED.
    #[test]
    fn bespoke_ui_without_nodes_dumps_empty_with_note() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            commands
                .spawn((
                    Node {
                        width: Val::Px(100.),
                        height: Val::Px(40.),
                        ..default()
                    },
                    bevy_picking::Pickable::default(),
                ))
                .with_children(|p| {
                    p.spawn(Text::new("Play"));
                });
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");

        // Control: the surface path still sees the interactable
        // (Pickable declares it) - the trees measure different
        // things.
        let surface = report.ui_surface.as_ref().expect("ui_surface captured");
        assert!(
            !surface.interactables.is_empty(),
            "control: the Pickable node is declared interactable"
        );

        let dump = require_dump(&report);
        assert!(
            nodes(&dump).is_empty(),
            "no AccessibilityNode exists: the dump must not invent any"
        );
        assert!(
            dump["notes"]
                .as_array()
                .expect("notes array")
                .iter()
                .any(|n| n
                    .as_str()
                    .is_some_and(|n| n.contains("no accessibility nodes"))),
            "the empty dump must disclose WHY (bevy populates the tree \
             only for widgets/authored nodes): {dump}"
        );
        assert_eq!(dump["complete"].as_bool(), Some(true), "nothing was missed");
    }

    // T-A11Y-6: past the node cap (512, the MAX_SURFACE_DELTA_NOTES
    // bounding precedent applied to nodes) the dump truncates AT
    // the cap, the exact suppressed count is a first-class field,
    // and the suppression is DISCLOSED - never silent. Complete
    // flips false: absent entries prove nothing (partial-dump
    // semantics).
    #[test]
    fn past_cap_nodes_truncate_with_disclosed_suppression() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.add_systems(bevy_app::Startup, |mut commands: Commands| {
            for _ in 0..517 {
                commands.spawn(AccessibilityNode::from(accesskit::Node::new(
                    accesskit::Role::Button,
                )));
            }
        });
        let report = run_scenario(&mut app, &scenario(1.0)).expect("run completes");
        let dump = require_dump(&report);

        assert_eq!(nodes(&dump).len(), 512, "the dump must truncate AT the cap");
        assert_eq!(
            dump["truncated"].as_u64(),
            Some(5),
            "exact suppressed count"
        );
        assert_eq!(
            dump["roots"].as_u64(),
            Some(512),
            "every survivor is a root here"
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

    #[derive(Resource, Default)]
    struct LateNode {
        spawned: bool,
    }

    // T-A11Y-7: mid-run nodes join the dump. The capture rides the
    // ui_surface recapture cadence (~2x/sec), so a node spawned at
    // frame 40 must be in the LATEST snapshot - pins periodic
    // capture, not a tick-0 one-shot. Mutation: capturing once at
    // the first settled frame flips this twin RED.
    #[test]
    fn mid_run_node_joins_the_dump() {
        let _slot = common::run_slot();
        let mut app = app_shell();
        app.init_resource::<LateNode>();
        app.add_systems(
            bevy_app::Update,
            |mut commands: Commands,
             mut late: ResMut<LateNode>,
             run_state: Option<Res<bevy_playtest::driver::RunState>>| {
                if late.spawned {
                    return;
                }
                let Some(frame) = run_state.map(|s| s.frame) else {
                    return;
                };
                if frame >= 40 {
                    commands.spawn(AccessibilityNode::from(accesskit::Node::new(
                        accesskit::Role::Alert,
                    )));
                    late.spawned = true;
                }
            },
        );
        let report = run_scenario(&mut app, &scenario(2.0)).expect("run completes");
        let dump = require_dump(&report);
        find_by_role(&dump, "Alert");
    }
}
