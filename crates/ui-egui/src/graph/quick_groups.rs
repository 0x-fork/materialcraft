//! Placement of the material graph's three movable toolbar groups.

use crate::i18n::tr;
use craft_ui::contract::Show as _;
use craft_ui::contract::{DropMark, DropOperation, DropTarget};
use craft_ui::menu::MenuItem;
use craft_ui::shell::OptionsBarDrag;
use egui::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Group {
    Nodes,
    Parent,
    Align,
}

impl Group {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Nodes => "Move quick nodes",
            Self::Parent => "Move Parent Size toolbar",
            Self::Align => "Move Stack and alignment toolbar",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct QuickLayout {
    pub(super) order: [Group; 3],
    floating: [Option<[f32; 2]>; 3],
}

impl Default for QuickLayout {
    fn default() -> Self {
        Self { order: [Group::Nodes, Group::Parent, Group::Align], floating: [None; 3] }
    }
}

impl QuickLayout {
    pub(super) fn floating(&self, group: Group) -> Option<[f32; 2]> {
        self.floating[group as usize]
    }

    pub(super) fn positions(&mut self, ui: &mut egui::Ui, group: Group) {
        let first = self.order.into_iter().find(|&other| other != group);
        if MenuItem::new(tr("Dock at start of row")).show(ui).ran {
            self.land(group, Landing::Dock(first));
        }
        if MenuItem::new(tr("Dock at end of row")).show(ui).ran {
            self.land(group, Landing::Dock(None));
        }
        let floating = self.floating(group).is_some();
        if MenuItem::new(tr("Floating")).radio_mark(floating).show(ui).ran && !floating {
            let inset = craft_ui::runtime::env::Env::of(ui).tokens.size.control.md;
            self.land(group, Landing::Floating([inset, 2.0 * inset]));
        }
    }

    pub(super) fn land(&mut self, group: Group, landing: Landing) {
        let slot = &mut self.floating[group as usize];
        match landing {
            Landing::Floating(at) => *slot = Some(at),
            Landing::Dock(before) => {
                *slot = None;
                // Insert the group at the marked gap, keeping the other groups in their order.
                let mut groups = self.order.into_iter().filter(|&other| other != group);
                let index = before.and_then(|next| groups.clone().position(|other| other == next)).unwrap_or(2);
                self.order = std::array::from_fn(|at| if at == index { group } else { groups.next().unwrap_or(group) });
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Landing {
    Floating([f32; 2]),
    Dock(Option<Group>),
}

pub(super) struct GroupTarget<'a> {
    pub group: Group,
    pub room: Rect,
    pub row: Rect,
    pub docked: &'a [(Group, Rect)],
    pub size: Vec2,
}

impl DropTarget<OptionsBarDrag> for GroupTarget<'_> {
    type Drop = (Landing, DropMark);

    fn accept(&self, drag: &OptionsBarDrag, at: Pos2, _: DropOperation) -> Option<Self::Drop> {
        if self.row.y_range().contains(at.y) {
            let mut others = self.docked.iter().filter(|(group, _)| *group != self.group);
            let before = others.clone().find(|(_, rect)| at.x < rect.center().x);
            let end = others.next_back().map_or(self.row.left(), |(_, rect)| rect.right());
            let x = before.map_or(end, |(_, rect)| rect.left());
            let mark = DropMark::line(egui::pos2(x, self.row.top()), egui::pos2(x, self.row.bottom()));
            return Some((Landing::Dock(before.map(|(group, _)| *group)), mark));
        }
        let offset = (at - self.room.min - drag.grab).into();
        let rect = crate::viewport_toolbars::floating_rect(self.room, offset, self.size);
        Some((Landing::Floating(offset), DropMark::region(rect)))
    }

    fn mark(&self, (_, mark): &Self::Drop) -> DropMark {
        *mark
    }
}
