//! Radio-group single-selection oracle (`radio_group_selection`).
//!
//! bevy_ui_widgets exposes radio groups as a `RadioGroup` ancestor whose
//! descendant `RadioButton` widgets opt into mutual exclusion; the
//! selection marker is `bevy_ui::Checked`. Apps update `Checked` themselves
//! (RadioGroup does not write it on its own), so forgetting to clear the
//! previous button leaves two `Checked` radio buttons in one group.
//!
//! Grouping rules:
//! - A `RadioButton` belongs to its nearest `RadioGroup` ancestor (the
//!   same ancestor walk bevy_ui_widgets uses for ValueChange routing).
//! - Without a `RadioGroup` ancestor, checked `RadioButton` siblings under
//!   the same parent form a sibling group.
//!
//! The check runs after the frame settles, so Commands-flushed removals
//! have already applied. Child ordering is irrelevant: membership is read
//! from live `ChildOf` links, and despawned entities simply disappear.

use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryState;
use bevy_ui::Checked;
use bevy_ui_widgets::{RadioButton, RadioGroup};
use std::collections::{HashMap, HashSet};

/// One radio group with more than one `Checked` radio button.
pub(crate) struct RadioGroupFinding {
    pub group: Entity,
    pub checked: Vec<Entity>,
}

pub(crate) fn find_violations(world: &World) -> Vec<RadioGroupFinding> {
    let mut radios = match QueryState::<Entity, With<RadioButton>>::try_new(world) {
        Some(state) => state,
        None => return Vec::new(),
    };
    let group_set: HashSet<Entity> = QueryState::<Entity, With<RadioGroup>>::try_new(world)
        .map(|mut state| state.iter(world).collect())
        .unwrap_or_default();

    let parent_of = |entity: Entity| -> Option<Entity> {
        world.get::<ChildOf>(entity).map(|child_of| child_of.0)
    };

    let mut by_group: HashMap<Entity, Vec<Entity>> = HashMap::new();
    for radio in radios.iter(world) {
        if world.get::<Checked>(radio).is_none() {
            continue;
        }
        let parent = parent_of(radio);
        let mut group = None;
        let mut cursor = parent;
        while let Some(ancestor) = cursor {
            if group_set.contains(&ancestor) {
                group = Some(ancestor);
                break;
            }
            cursor = parent_of(ancestor);
        }
        // Sibling fallback: no RadioGroup ancestor, but checked radio
        // buttons sharing a parent are still a group by selection marker.
        let group = group.or(parent);
        if let Some(group) = group {
            by_group.entry(group).or_default().push(radio);
        }
    }

    let mut findings: Vec<RadioGroupFinding> = by_group
        .into_iter()
        .filter(|(_, checked)| checked.len() > 1)
        .map(|(group, mut checked)| {
            checked.sort_by_key(|entity| entity.to_bits());
            RadioGroupFinding { group, checked }
        })
        .collect();
    findings.sort_by_key(|finding| finding.group.to_bits());
    findings
}
