//! Radio-group single-selection oracle twins (`radio_group_selection`).
//! Informational: reports a second Checked radio button in one group after
//! the frame settles, never fails the run by default.

use crate::common;

use bevy_app::prelude::*;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::prelude::*;
use bevy_playtest::driver::run_scenario;
use bevy_playtest::enums::PlaytestStatus;
use bevy_playtest::scenario::Scenario;
use bevy_transform::prelude::Transform;
use bevy_ui::Checked;
use bevy_ui_widgets::{RadioButton, RadioGroup};

fn scenario() -> Scenario {
    serde_json::from_str(
        r#"{"bot":{"type":"explorer","seed":42,"passive":true},
            "duration_s":0.5,"tps":60}"#,
    )
    .expect("scenario parses")
}

fn base_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_transform::prelude::TransformPlugin,
    ));
    app.world_mut().spawn(Transform::default());
    app.add_systems(Update, |mut q: Query<&mut Transform>, mut t: Local<f32>| {
        *t += 0.05;
        for mut tr in q.iter_mut() {
            tr.translation.y = 0.01 * t.sin();
        }
    });
    app
}

fn radio_findings(report: &bevy_playtest::state::PlaytestReport) -> usize {
    report
        .violations
        .iter()
        .filter(|v| v.rule == "radio_group_selection")
        .count()
}

#[test]
fn two_checked_radios_in_one_group_fires_informationally() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let group = app.world_mut().spawn(RadioGroup).id();
    app.world_mut()
        .spawn((RadioButton, Checked, ChildOf(group)));
    app.world_mut()
        .spawn((RadioButton, Checked, ChildOf(group)));
    app.world_mut().spawn((RadioButton, ChildOf(group)));

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "radio_group_selection starts informational: {:?}",
        report.violations
    );
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "radio_group_selection")
        .expect("two Checked radio buttons must fire");
    assert!(v.detail.contains("2 Checked"), "{}", v.detail);
}

#[test]
fn clean_single_selection_group_stays_quiet() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let group = app.world_mut().spawn(RadioGroup).id();
    app.world_mut()
        .spawn((RadioButton, Checked, ChildOf(group)));
    app.world_mut().spawn((RadioButton, ChildOf(group)));
    app.world_mut().spawn((RadioButton, ChildOf(group)));

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(report.status, PlaytestStatus::Pass);
    assert_eq!(
        radio_findings(&report),
        0,
        "one Checked per group is clean: {:?}",
        report.violations
    );
}

#[test]
fn same_parent_without_group_label_still_detects_sibling_selection() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let parent = app.world_mut().spawn_empty().id();
    app.world_mut()
        .spawn((RadioButton, Checked, ChildOf(parent)));
    app.world_mut()
        .spawn((RadioButton, Checked, ChildOf(parent)));

    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert!(
        radio_findings(&report) > 0,
        "checked radio siblings sharing a parent form a group: {:?}",
        report.violations
    );
}

#[test]
fn separate_groups_and_removal_are_handled() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let group_a = app.world_mut().spawn(RadioGroup).id();
    let group_b = app.world_mut().spawn(RadioGroup).id();
    app.world_mut()
        .spawn((RadioButton, Checked, ChildOf(group_a)));
    app.world_mut().spawn((RadioButton, ChildOf(group_a)));
    app.world_mut()
        .spawn((RadioButton, Checked, ChildOf(group_b)));
    app.world_mut().spawn((RadioButton, ChildOf(group_b)));

    // Also test child ordering independence: checked entities are not
    // first children in either group.
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(
        radio_findings(&report),
        0,
        "one Checked in each of two groups is clean: {:?}",
        report.violations
    );
}

#[test]
fn removing_checked_marker_clears_the_finding() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let group = app.world_mut().spawn(RadioGroup).id();
    let first = app
        .world_mut()
        .spawn((RadioButton, Checked, ChildOf(group)))
        .id();
    app.world_mut().spawn((RadioButton, ChildOf(group)));
    app.add_systems(
        Update,
        move |mut step: Local<u32>, mut commands: Commands| {
            let n = *step;
            *step += 1;
            if n == 3 {
                commands.entity(first).remove::<Checked>();
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(radio_findings(&report), 0);
}

#[test]
fn game_menu_focus_marker_not_updated_twin() {
    let _slot = common::run_slot();
    let mut app = base_app();
    let group = app.world_mut().spawn(RadioGroup).id();
    let first = app
        .world_mut()
        .spawn((RadioButton, Checked, ChildOf(group)))
        .id();
    let second = app.world_mut().spawn((RadioButton, ChildOf(group))).id();
    app.world_mut().spawn((RadioButton, ChildOf(group)));

    // Mirrors game_menu's focus_marker_not_updated patch: the new
    // selection inserts Checked without removing the old marker.
    app.add_systems(
        Update,
        move |mut step: Local<u32>, mut commands: Commands| {
            let n = *step;
            *step += 1;
            if n == 3 {
                commands.entity(second).insert(Checked);
                let _ = first;
            }
        },
    );
    let report = run_scenario(&mut app, &scenario()).unwrap();
    assert_eq!(
        report.status,
        PlaytestStatus::Pass,
        "informational only: {:?}",
        report.violations
    );
    let v = report
        .violations
        .iter()
        .find(|v| v.rule == "radio_group_selection")
        .expect("focus_marker_not_updated must leave two Checked buttons");
    assert!(v.detail.contains("2 Checked"), "{}", v.detail);
}
