//! Placing the toolbars inside a viewport. Craft UI's grips and drop targets own the drag session.

use craft_ui::contract::{DropMark, DropOperation, DropTarget, DropZone, Props as _, Show as _, ShowContainer as _};
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::primitives::{IconSpec, paint_icon};
use craft_ui::runtime::{
    drag,
    env::{Env, with_env},
    measure,
};
use craft_ui::shell::{BarGrip, OptionsBarDrag};
use craft_ui::style::DataColor;
use egui::emath::GuiRounding as _;
use egui::{Align, Layout, Pos2, Rect, Ui, UiBuilder, Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::MaterialCraftApp;
use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Place {
    Left,
    Right,
    Top,
    Bottom,
    /// Top-left corner in points from the panel's top-left corner.
    Floating([f32; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ToolbarLayout {
    tools: Place,
    display: Place,
    image: Place,
}

impl Default for ToolbarLayout {
    fn default() -> Self {
        Self { tools: Place::Left, display: Place::Bottom, image: Place::Bottom }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Toolbar {
    Tools,
    Display,
    Image,
}

impl Toolbar {
    fn place(self, layout: &mut ToolbarLayout) -> &mut Place {
        match self {
            Self::Tools => &mut layout.tools,
            Self::Display => &mut layout.display,
            Self::Image => &mut layout.image,
        }
    }

    pub(crate) fn grip(self, ui: &mut Ui, layout: &mut ToolbarLayout) -> bool {
        let label = match self {
            Self::Tools => "Move 3D view tools",
            Self::Display => "Move 3D view display bar",
            Self::Image => "Move 2D view display bar",
        };
        let across = self == Self::Tools && matches!(layout.tools, Place::Left | Place::Right);
        grip(ui, label, across, |ui| self.position_rows(ui, layout))
    }
}

/// The grip owns the drag and its context menu offers the same placement choices to the keyboard.
pub(crate) fn grip(ui: &mut Ui, label: &'static str, across: bool, mut positions: impl FnMut(&mut Ui)) -> bool {
    let grip = with_env(
        ui,
        |scope| scope.size = Some(craft_theme::ControlSize::Md),
        |ui| {
            // BarGrip supplies the hit target, focus and drag. Give its catalog icon the toolbar's black ink.
            let opacity = ui.opacity();
            ui.set_opacity(0.0);
            let grip = BarGrip::new().id_salt(label).label(tr(label)).tooltip(tr(label)).show(ui);
            ui.set_opacity(opacity);
            paint_grip(ui, grip.rect, across);
            grip
        },
    );
    Menu::context(tr(label), &grip).show(ui, |ui, _| positions(ui));
    if !drag::sourced_by(ui.ctx(), grip.id) {
        return false;
    }
    if let Some(origin) = ui.input(|input| input.pointer.press_origin()) {
        drag::amend::<OptionsBarDrag>(ui.ctx(), |drag| drag.grab = origin - grip.rect.min);
    }
    true
}

fn paint_grip(ui: &Ui, bounds: Rect, across: bool) {
    let env = Env::of(ui);
    let icon = IconSpec::svg(craft_behavior::IconId::new("grip")).data_color(DataColor::new(egui::Color32::BLACK));
    // A fractional toolbar origin otherwise gives the same dots different pixel coverage.
    let layer = ui.layer_id();
    let screen = ui.ctx().layer_transform_to_global(layer).unwrap_or_default();
    let corner = (screen * bounds.min).round_to_pixels(ui.ctx().pixels_per_point());
    let rect = Rect::from_min_size(screen.inverse() * corner, bounds.size());
    let first = across.then(|| ui.ctx().graphics(|graphics| graphics.get(layer).map_or(0, |list| list.next_idx().0)));
    paint_icon(ui.painter(), &env.tokens, env.direction, rect, &icon);
    // The catalog paints the icon as textured meshes. Turn just those meshes at the head of a vertical strip.
    if let Some(first) = first {
        ui.ctx().graphics_mut(|graphics| {
            let list = graphics.entry(layer);
            for index in first..list.next_idx().0 {
                list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                    if let egui::Shape::Mesh(mesh) = &mut clipped.shape {
                        std::sync::Arc::make_mut(mesh).rotate(egui::emath::Rot2::from_angle(std::f32::consts::FRAC_PI_2), rect.center());
                    }
                });
            }
        });
    }
}

struct BarTarget {
    toolbar: Toolbar,
    room: Rect,
    side: f32,
    rail_width: f32,
    floating_width: f32,
    dock_room: Rect,
}

impl BarTarget {
    /// Reserves the bar's edge from the remaining scene. Floating leaves the whole scene free.
    fn rect(&self, place: Place, remaining: &mut Rect) -> Rect {
        let room = *remaining;
        let (bar, rest) = match place {
            Place::Left => room.split_left_right_at_x((room.left() + self.rail_width).min(room.right())),
            Place::Right => {
                let (rest, bar) = room.split_left_right_at_x((room.right() - self.rail_width).max(room.left()));
                (bar, rest)
            }
            Place::Top => room.split_top_bottom_at_y((room.top() + self.side).min(room.bottom())),
            Place::Bottom => {
                let (rest, bar) = room.split_top_bottom_at_y((room.bottom() - self.side).max(room.top()));
                (bar, rest)
            }
            Place::Floating([x, y]) => {
                return floating_rect(self.room, [x, y], vec2(self.floating_width, self.side));
            }
        };
        *remaining = rest;
        bar
    }
}

impl DropTarget<OptionsBarDrag> for BarTarget {
    type Drop = (Place, Rect);

    fn accept(&self, drag: &OptionsBarDrag, at: Pos2, _: DropOperation) -> Option<Self::Drop> {
        let room = self.room;
        let place = if at.y <= room.top() + self.side {
            Place::Top
        } else if at.y >= room.bottom() - self.side {
            Place::Bottom
        } else if self.toolbar == Toolbar::Tools && at.x <= room.left() + self.rail_width {
            Place::Left
        } else if self.toolbar == Toolbar::Tools && at.x >= room.right() - self.rail_width {
            Place::Right
        } else {
            Place::Floating((at - room.min - drag.grab).into())
        };
        let mut dock = self.dock_room;
        Some((place, self.rect(place, &mut dock)))
    }

    fn mark(&self, (_, rect): &Self::Drop) -> DropMark {
        DropMark::region(*rect)
    }
}

pub(crate) fn show(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    bars: &[(Toolbar, f32)],
    mut draw_bar: impl FnMut(Toolbar, &mut MaterialCraftApp, &mut Ui, bool) -> bool,
    scene: impl FnOnce(&mut MaterialCraftApp, &mut Ui),
) {
    let room = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    if !room.is_positive() {
        return;
    }
    let tokens = &Env::of(ui).tokens;
    let side = tokens.size.control.md;
    let mut remaining = room;
    let mut moving = None;
    for &(toolbar, floating_width) in bars {
        let target = BarTarget { toolbar, room, side, rail_width: side + 2.0 * tokens.space.pad.control, floating_width, dock_room: remaining };
        let place = *toolbar.place(&mut app.ui.view_toolbars);
        let rect = target.rect(place, &mut remaining);
        let dragging = if matches!(place, Place::Floating(_)) {
            floating(ui, toolbar, room, rect, |bar| draw_bar(toolbar, app, bar, false))
        } else {
            let mut bar = child(ui, rect, toolbar);
            draw_bar(toolbar, app, &mut bar, matches!(place, Place::Left | Place::Right))
        };
        if dragging {
            moving = Some(target);
        }
    }
    if remaining.is_positive() {
        scene(app, &mut child(ui, remaining, "scene"));
    }
    if let Some(target) = moving {
        let landed = drop_in(ui, room, &target);
        if let Some((place, _)) = landed {
            *target.toolbar.place(&mut app.ui.view_toolbars) = place;
            ui.ctx().request_repaint();
        }
    }
    ui.advance_cursor_after_rect(room);
}

pub(crate) fn floating_rect(room: Rect, at: [f32; 2], size: Vec2) -> Rect {
    let size = size.min(room.size());
    let offset = Vec2::from(at).max(Vec2::ZERO).min(room.size() - size);
    Rect::from_min_size(room.min + offset, size)
}

pub(crate) fn floating<R>(ui: &Ui, id: impl egui::AsIdSalt, room: Rect, rect: Rect, draw: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Area::new(ui.scope_id().with(id))
        .order(egui::Order::Middle)
        .fixed_pos(rect.min)
        .default_size(rect.size())
        .movable(false)
        .constrain_to(room)
        .show(ui.ctx(), |ui| {
            ui.set_min_size(rect.size());
            draw(&mut child(ui, rect, "bar"))
        })
        .inner
}

pub(crate) fn drop_in<T: DropTarget<OptionsBarDrag>>(ui: &Ui, room: Rect, target: &T) -> Option<T::Drop> {
    if measure::active(ui.ctx()) {
        return None;
    }
    ui.ctx().request_repaint();
    let owner = ui.scope_id().with("toolbar drop");
    egui::Area::new(owner)
        .order(egui::Order::Foreground)
        .fixed_pos(room.min)
        .default_size(room.size())
        .movable(false)
        .constrain_to(room)
        .show(ui.ctx(), |ui| {
            ui.set_min_size(room.size());
            let ctx = ui.ctx();
            let ordinal = drag::next_ordinal(ctx, owner);
            let delivered = drag::zone_target::<OptionsBarDrag, _>(ui, owner, DropZone::new(ui.layer_id(), room), target);
            // Releasing can immediately remount a dock pane. Capture the winning placement while its layer still exists.
            delivered.or_else(|| {
                let at = ui.input(|i| i.pointer.button_released(egui::PointerButton::Primary).then(|| i.pointer.interact_pos()).flatten())?;
                if !room.contains(at) || !drag::winning(ctx, owner, ordinal) || ctx.layer_id_at(at) != Some(ui.layer_id()) {
                    return None;
                }
                target.accept(&*drag::active::<OptionsBarDrag>(ctx)?, at, DropOperation::Move)
            })
        })
        .inner
}

fn child(ui: &mut Ui, rect: Rect, id: impl egui::AsIdSalt) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}

impl Toolbar {
    fn position_rows(self, ui: &mut Ui, layout: &mut ToolbarLayout) {
        let place = self.place(layout);
        for (next, label) in [(Place::Top, "Top"), (Place::Bottom, "Bottom"), (Place::Left, "Left"), (Place::Right, "Right")] {
            if matches!(next, Place::Left | Place::Right) && self != Toolbar::Tools {
                continue;
            }
            if MenuItem::new(tr(label)).radio_mark(*place == next).show(ui).ran {
                *place = next;
            }
        }
        let floating = matches!(place, Place::Floating(_));
        if MenuItem::new(tr("Floating")).radio_mark(floating).show(ui).ran && !floating {
            let inset = Env::of(ui).tokens.size.control.md;
            *place = Place::Floating([inset, inset]);
        }
    }
}
