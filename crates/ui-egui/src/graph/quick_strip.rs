//! Row 2 of a material graph's toolbar: the quick nodes as a strip of coloured tiles, then the parent size and the
//! alignment tools. A row too narrow for all of them folds a group behind its "more" arrows, the alignment tools first,
//! then the parent size, then the last tiles.

use super::toolbar::{ATOMIC_QUICK, alignment_panel, alignment_tools, import_menu, parent_size, stack_checkbox};
use super::{NodeBadge, NodePalette, NodeType};
use super::{quick_group::QuickGroup, quick_group_target::QuickGroupTarget};
use super::{quick_node_tile::QuickNodeTile, quick_strip_plan::QuickStripPlan};
use crate::{MaterialCraftApp, i18n::tr};
use craft_behavior::IconId;
use craft_theme::{ControlSize, CustomVariant, Tokens, Variant, VariantLook};
use craft_ui::{
    bars::{Bar, BarKind},
    buttons::{IconButton, icon_button::IconButtonStyleKey},
    contract::{Bind, Gap, PadEdges, PopupKind, Props as _, Show as _, ShowContainer as _, Trigger},
    display::{Elide, Shade, Text},
    layout_components::Row,
    menu::{Menu, MenuItem},
    popover::Popover,
    primitives::IconSpec,
    runtime::{commands::CommandRef, env::Env},
    style::{DataColor, GlyphRole, StyleCx, rgba_color},
};
use egui::{Shape, Ui, vec2};
use serde_json::json;

/// The clear line between two tiles, in points.
const SEAM: f32 = 1.0;

pub(super) const ANNOTATION_BUTTON: CustomVariant = CustomVariant::new::<IconButtonStyleKey>("materialcraft.graph-annotation-button", add_button_look);
const NODE_TILE: CustomVariant = CustomVariant::new::<IconButtonStyleKey>("materialcraft.graph-node-tile", |tokens| {
    let mut look = add_button_look(tokens);
    // The ToolRail role uses muted ink at rest
    look.text.hover = tokens.color.text.muted;
    look
});

fn add_button_look(tokens: &Tokens) -> VariantLook {
    let mut look = Variant::GHOST.resolve(tokens);
    look.edge = None;
    look.fill.hover = look.fill.rest;
    look.text.hover = look.text.rest;
    look
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, annotations: Vec<(&'static str, CommandRef, &'static str)>) {
    let env = Env::of(ui);
    let grip = StyleCx::of_env(ui.ctx(), &env).control_of(ControlSize::Md).icon;
    let prefs = &app.ui.prefs;
    let (nodes, parent, align, thumbs) = (prefs.show_node_toolbar, prefs.show_parent_toolbar, prefs.show_align_tools, prefs.show_thumbs_toolbar);

    let quick = ATOMIC_QUICK.iter().flat_map(|group| group.iter()).map(|(def, icon)| QuickNodeTile {
        icon,
        command: CommandRef::with_params("ui.graph.quickAdd", json!({"def": def})),
        label: None,
        node: Some(NodeType::Material(def)),
    });
    let plain = annotations.into_iter().map(|(icon, command, label)| {
        let node = command.params.get("def").is_some().then_some(NodeType::Material(super::toolbar::DOT.0));
        QuickNodeTile { icon, command, label: Some(label), node }
    });
    let tiles: Vec<QuickNodeTile> = if nodes { quick.chain(plain).collect() } else { Vec::new() };

    let pitch = env.tokens.size.control.md + SEAM;
    let widths = app.graph.strip;

    let layout = app.ui.graph_toolbars;
    let room = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    if !room.is_positive() {
        return;
    }

    let visible = |group| match group {
        QuickGroup::Nodes => nodes,
        QuickGroup::Parent => parent,
        QuickGroup::Align => align,
    };
    let docked = |group| visible(group) && layout.floating(group).is_none();
    let pad = 2.0 * env.tokens.space.pad.control;
    let plan = QuickStripPlan::fit(
        room.width() - pad,
        if docked(QuickGroup::Nodes) { tiles.len() } else { 0 },
        pitch,
        grip,
        docked(QuickGroup::Parent).then_some(widths.parent),
        docked(QuickGroup::Align).then_some(widths.align),
    );
    let mut moving = None;
    let mut docked_rects = Vec::new();
    let row = bar("Quick nodes")
        .show(ui, |ui, _| {
            docked_rects.clear();
            for group in layout.order.into_iter().filter(|&group| docked(group)) {
                let (rect, active) = group_row(app, ui, group, &tiles, plan);
                docked_rects.push((group, rect));
                if active {
                    moving = Some(group);
                }
            }
            if thumbs {
                super::toolbar::node_image_cache(ui);
            }
        })
        .output
        .response
        .rect;

    let size = |group| {
        vec2(
            pad + match group {
                QuickGroup::Nodes => grip + pitch * tiles.len() as f32,
                QuickGroup::Parent => widths.parent.0,
                QuickGroup::Align => widths.align.0,
            },
            row.height(),
        )
    };
    for group in layout.order.into_iter().filter(|&group| visible(group)) {
        let Some(at) = layout.floating(group) else { continue };
        let rect = crate::viewport_toolbar::floating_rect(room, at, size(group));
        let plan = QuickStripPlan::fit(
            rect.width() - pad,
            if group == QuickGroup::Nodes { tiles.len() } else { 0 },
            pitch,
            grip,
            (group == QuickGroup::Parent).then_some(widths.parent),
            (group == QuickGroup::Align).then_some(widths.align),
        );
        crate::viewport_toolbar::floating(ui, group, room, rect, |ui| {
            let _ = bar(group.label()).show(ui, |ui, _| {
                if group_row(app, ui, group, &tiles, plan).1 {
                    moving = Some(group);
                }
            });
        });
    }
    if let Some(group) = moving {
        let target = QuickGroupTarget { group, room, row, docked: &docked_rects, size: size(group) };
        if let Some((landing, _)) = crate::viewport_toolbar::drop_in(ui, room, &target) {
            app.ui.graph_toolbars.land(group, landing);
            ui.ctx().request_repaint();
        }
    }
}

fn bar(label: &'static str) -> Bar<'static> {
    Bar::new(tr(label), BarKind::Tool).control_size(ControlSize::Md).gap(Gap::None).pad_edges(PadEdges::Inline)
}

fn group_row(app: &mut MaterialCraftApp, ui: &mut Ui, group: QuickGroup, tiles: &[QuickNodeTile], plan: QuickStripPlan) -> (egui::Rect, bool) {
    let gap = if group == QuickGroup::Nodes { Gap::None } else { Gap::Tight };
    let mut moving = false;
    let row = Row::new()
        .id_salt(group)
        .gap(gap)
        .show(ui, |ui, _| {
            moving = crate::viewport_toolbar::grip(ui, group.label(), false, |ui| app.ui.graph_toolbars.positions(ui, group));
            match group {
                QuickGroup::Nodes => {
                    let (shown, folded) = tiles.split_at(plan.tiles);
                    for tile in shown {
                        show_tile(ui, tile);
                    }
                    if !folded.is_empty() {
                        more_tiles(ui, folded);
                    }
                }
                QuickGroup::Parent => {
                    if plan.parent_whole {
                        parent_size(app, ui)
                    } else {
                        folded_parent_size(app, ui)
                    }
                }
                QuickGroup::Align => {
                    stack_checkbox(app, ui);
                    if plan.align_whole { alignment_tools(ui) } else { folded_alignment_tools(app, ui) }
                }
            }
        })
        .output;
    let width = row.rect.width();
    match group {
        QuickGroup::Nodes => import_menu(app, ui, &row),
        QuickGroup::Parent => {
            let widths = &mut app.graph.strip.parent;
            *(if plan.parent_whole { &mut widths.0 } else { &mut widths.1 }) = width;
        }
        QuickGroup::Align => {
            let widths = &mut app.graph.strip.align;
            *(if plan.align_whole { &mut widths.0 } else { &mut widths.1 }) = width;
        }
    }
    (row.rect, moving)
}

/// Function and processor graphs use a passthrough for the Dot helper.
pub(super) fn function_dot(ui: &mut Ui) {
    let op = "passthrough";
    let tile = QuickNodeTile {
        command: CommandRef::with_params("ui.graph.quickAdd", json!({"def": op})),
        icon: crate::function::library::operation_icon(op),
        label: Some("Dot"),
        node: Some(NodeType::Function(op)),
    };
    show_tile(ui, &tile);
}

/// The three FX-Map operations fold before the annotation buttons and routing Dot.
pub(super) fn pattern(ui: &mut Ui, annotations: &[(&'static str, CommandRef, &'static str)]) {
    use materialcraft_engine::core::PatternNodeKind;
    let tile = |kind: PatternNodeKind| QuickNodeTile {
        command: CommandRef::with_params("ui.graph.quickAdd", json!({"def": kind.native_id()})),
        icon: crate::pattern::kind::icon_name(kind),
        label: Some(kind.label()),
        node: Some(NodeType::Pattern(kind)),
    };
    let operations = [PatternNodeKind::Quadrant, PatternNodeKind::Switch, PatternNodeKind::Iterate].map(tile);
    let control = Env::of(ui).tokens.size.control.md;
    let width = (operations.len() + 1) as f32 * (control + SEAM) + annotations.len() as f32 * control;
    // A horizontally scrolling bar offers its content more space than the viewport beside its trailing tools
    let fits = width <= ui.available_rect_before_wrap().intersect(ui.clip_rect()).width();
    Row::new().gap(Gap::None).show(ui, |ui, _| {
        if fits {
            for operation in &operations {
                show_tile(ui, operation);
            }
        } else {
            more_tiles(ui, &operations);
        }
        super::toolbar::annotation_buttons(ui, annotations);
        show_tile(ui, &tile(PatternNodeKind::Dot));
    });
}

/// A tile takes one toolbar control's width with the node's icon.
fn show_tile(ui: &mut Ui, tile: &QuickNodeTile) {
    let mut icon = IconSpec::svg(IconId::new(tile.icon));
    let env = Env::of(ui);
    let cx = StyleCx::of_env(ui.ctx(), &env);
    let palette = NodePalette::from_style(&cx);
    let tone = tile.node.filter(|node| !node.is_routing_dot()).map(|node| palette.tone(node));
    if let Some(tone) = tone {
        let ink = palette.material.glyph_ink(tone, cx.contrast());
        icon = icon.data_color(DataColor::new(rgba_color(ink)));
    }

    // The type swatch stays visible under the pointer; the button supplies press and keyboard focus
    let ground = ui.painter().add(Shape::Noop);
    let mut button = IconButton::command(icon, tile.command.clone()).glyphs(GlyphRole::ToolRail).variant(Variant::Custom(NODE_TILE));
    if let Some(label) = tile.label {
        button = button.label(tr(label)).tooltip(tr(label));
    }

    let rect = button.show(ui).response.rect;
    if let Some(tone) = tone {
        ui.painter().set(ground, Shape::rect_filled(rect, 0.0, rgba_color(tone)));
    }

    ui.add_space(SEAM);
}

/// The "more" button of a folded group: two arrows, named `label`.
fn more_button(ui: &mut Ui, label: &'static str, popup: PopupKind) -> egui::Response {
    IconButton::new(IconSpec::svg(IconId::new("caret-double-right-bold"))).label(label).tooltip(label).popup(popup).show(ui).response
}

/// The tiles the strip has no room for, as a menu of their commands.
fn more_tiles(ui: &mut Ui, tiles: &[QuickNodeTile]) {
    let label = tr("More nodes");
    let button = more_button(ui, label, PopupKind::Menu);
    Menu::new(label).opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        let ctx = ui.ctx().clone();
        let env = Env::of(ui);
        let cx = StyleCx::of_env(&ctx, &env);
        let palette = NodePalette::from_style(&cx);
        for tile in tiles {
            let badge = tile.node.map(|node| NodeBadge::new(node, &palette, &cx));
            let icon = badge.as_ref().map_or_else(|| IconSpec::svg(IconId::new(tile.icon)), |badge| badge.icon());
            let mut item = MenuItem::command(tile.command.clone()).icon(icon);
            if let Some(label) = tile.label {
                item = item.label(tr(label));
            }

            let _ = item.show(ui);
        }
    });
}

/// The parent size, folded to its caption and a button that opens it.
fn folded_parent_size(app: &mut MaterialCraftApp, ui: &mut Ui) {
    Text::new(tr("Parent size:")).shade(Shade::Muted).elide(Elide::End).show(ui);
    let label = tr("Show the parent size");
    let button = more_button(ui, label, PopupKind::Dialog);
    if button.clicked() {
        app.graph.parent_size_open = !app.graph.parent_size_open;
    }

    let mut open = app.graph.parent_size_open;
    let _ = Popover::new(tr("Parent size"), Bind::bound(&mut open)).opened_by(&button).show(ui, |ui, _| parent_size(app, ui));
    app.graph.parent_size_open = open;
}

/// The alignment tools, folded to a button that opens them in a panel, which stays open while they are used.
fn folded_alignment_tools(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let label = tr("More alignment tools");
    let button = more_button(ui, label, PopupKind::Dialog);
    if button.clicked() {
        app.graph.alignment_open = !app.graph.alignment_open;
    }

    let mut open = app.graph.alignment_open;
    let _ = Popover::new(tr("Node alignment tools"), Bind::bound(&mut open)).opened_by(&button).show(ui, |ui, _| alignment_panel(app, ui));
    app.graph.alignment_open = open;
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARENT: (f32, f32) = (270.0, 120.0);
    const ALIGN: (f32, f32) = (330.0, 110.0);

    /// Guards the folding order and the row's width: a group folds only when the row needs it, and what is left fits.
    #[test]
    fn a_narrow_row_folds_the_alignment_tools_then_the_parent_size_then_tiles() {
        let at = |width| QuickStripPlan::fit(width, 32, 25.0, 16.0, Some(PARENT), Some(ALIGN));
        let (wide, less, narrow, tight) = (at(1500.0), at(1250.0), at(1050.0), at(700.0));
        assert!(wide.align_whole && wide.parent_whole && wide.tiles == 32);
        assert!(!less.align_whole && less.parent_whole && less.tiles == 32);
        assert!(!narrow.parent_whole && narrow.tiles == 32);
        assert!(tight.tiles > 0 && tight.tiles < 32);
        assert!(16.0 + (tight.tiles + 1) as f32 * 25.0 + PARENT.1 + ALIGN.1 <= 700.0, "the tiles and their More button fit beside the folded groups");
        assert_eq!(at(0.0).tiles, 0);
    }
}
