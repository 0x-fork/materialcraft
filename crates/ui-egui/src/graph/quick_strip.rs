//! Row 2 of a material graph's toolbar: the quick nodes as a strip of coloured tiles, then the parent size and the
//! alignment tools. A row too narrow for all of them folds a group behind its "more" arrows, the alignment tools first,
//! then the parent size, then the last tiles.

use super::toolbar::{ATOMIC_QUICK, alignment_panel, alignment_tools, import_menu, parent_size, stack_checkbox};
use super::toolbar_colors::ToolbarColors;
use crate::{MaterialCraftApp, i18n::tr};
use craft_behavior::IconId;
use craft_theme::ControlSize;
use craft_ui::{
    bars::{Bar, BarKind},
    buttons::IconButton,
    contract::{Bind, Gap, PadEdges, PopupKind, Props as _, Show as _, ShowContainer as _, Trigger},
    display::{Elide, Shade, Text},
    layout_components::Row,
    menu::{Menu, MenuItem},
    popover::Popover,
    primitives::IconSpec,
    runtime::{commands::CommandRef, env::Env},
    style::{DataColor, GlyphRole, StyleCx, rgba_color},
};
use egui::{Rect, Sense, Shape, Ui, vec2};
use serde_json::json;

/// The clear line between two tiles, in points.
const SEAM: f32 = 1.0;
/// The width of the grip that starts a group.
const GRIP: f32 = 10.0;

/// What a group takes of the row, whole and folded, as each last showed; the first frame goes by the defaults.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StripWidths {
    parent: (f32, f32),
    align: (f32, f32),
}

impl Default for StripWidths {
    fn default() -> Self {
        Self { parent: (270.0, 120.0), align: (330.0, 110.0) }
    }
}

/// What row 2 shows in its width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    tiles: usize,
    parent_whole: bool,
    align_whole: bool,
}

/// Folds groups until the row fits `width`. `tiles` tiles stand `pitch` apart; a hidden group has no widths.
fn plan(width: f32, tiles: usize, pitch: f32, parent: Option<(f32, f32)>, align: Option<(f32, f32)>) -> Plan {
    let (parent, align) = (parent.unwrap_or_default(), align.unwrap_or_default());
    let strip = if tiles == 0 { 0.0 } else { GRIP + tiles as f32 * pitch };
    if strip + parent.0 + align.0 <= width {
        return Plan { tiles, parent_whole: true, align_whole: true };
    }
    if strip + parent.0 + align.1 <= width {
        return Plan { tiles, parent_whole: true, align_whole: false };
    }
    let room = width - parent.1 - align.1;
    if strip <= room {
        return Plan { tiles, parent_whole: false, align_whole: false };
    }
    // The "more" button takes a tile's place
    let fit = ((room - GRIP - pitch) / pitch).floor().max(0.0) as usize;
    Plan { tiles: fit.min(tiles), parent_whole: false, align_whole: false }
}

/// One button of the strip: its icon, command and name, with its tone and ink when it adds a node.
struct Tile {
    icon: &'static str,
    command: CommandRef,
    label: Option<&'static str>,
    tone: Option<(craft_theme::Rgba, craft_theme::Rgba)>,
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, annotations: Vec<(&'static str, CommandRef, &'static str)>) {
    let env = Env::of(ui);
    let colors = StyleCx::of_env(ui.ctx(), &env).token_group::<ToolbarColors>();
    let prefs = &app.ui.prefs;
    let (nodes, parent, align, thumbs) = (prefs.show_node_toolbar, prefs.show_parent_toolbar, prefs.show_align_tools, prefs.show_thumbs_toolbar);

    let quick = ATOMIC_QUICK.iter().flat_map(|group| group.iter()).map(|(def, icon)| Tile {
        icon,
        command: CommandRef::with_params("ui.graph.quickAdd", json!({"def": def})),
        label: None,
        tone: colors.quick(def),
    });
    let plain = annotations.into_iter().map(|(icon, command, label)| Tile { icon, command, label: Some(label), tone: None });
    let tiles: Vec<Tile> = if nodes { quick.chain(plain).collect() } else { Vec::new() };

    let pitch = env.tokens.size.control.md + SEAM;
    let widths = app.graph.strip;
    // The bar keeps its padding at both ends
    let room = ui.available_width() - 2.0 * env.tokens.space.pad.control;
    let plan = plan(room, tiles.len(), pitch, parent.then_some(widths.parent), align.then_some(widths.align));
    let (shown, folded) = tiles.split_at(plan.tiles);

    // The row body may run twice in a pass (measured, then shown); the last run's widths are the shown ones
    let _ = Bar::new(tr("Quick nodes"), BarKind::Tool).control_size(ControlSize::Md).gap(Gap::None).pad_edges(PadEdges::Inline).show(ui, |ui, _| {
        if nodes {
            let strip = Row::new().gap(Gap::None).show(ui, |ui, _| {
                grip(ui, &colors);
                for tile in shown {
                    show_tile(ui, tile);
                }
                if !folded.is_empty() {
                    more_tiles(ui, folded);
                }
            });
            import_menu(app, ui, &strip.output);
        }
        if parent {
            let group = Row::new().gap(Gap::Tight).show(ui, |ui, _| {
                grip(ui, &colors);
                if plan.parent_whole { parent_size(app, ui) } else { folded_parent_size(app, ui) }
            });
            let width = group.output.rect.width();
            let kept = &mut app.graph.strip.parent;
            *(if plan.parent_whole { &mut kept.0 } else { &mut kept.1 }) = width;
        }
        if align {
            let group = Row::new().gap(Gap::Tight).show(ui, |ui, _| {
                grip(ui, &colors);
                stack_checkbox(app, ui);
                if plan.align_whole { alignment_tools(ui) } else { folded_alignment_tools(app, ui) }
            });
            let width = group.output.rect.width();
            let kept = &mut app.graph.strip.align;
            *(if plan.align_whole { &mut kept.0 } else { &mut kept.1 }) = width;
        }
        if thumbs {
            super::toolbar::node_image_cache(ui);
        }
    });
}

/// A tile: the command's icon button on the node's tone, a clear line from the next.
fn show_tile(ui: &mut Ui, tile: &Tile) {
    let mut icon = IconSpec::svg(IconId::new(tile.icon));
    if let Some((_, ink)) = tile.tone {
        icon = icon.data_color(DataColor::new(rgba_color(ink)));
    }
    // The tone lies under the button, whose own face adds the hover, press and focus looks
    let ground = ui.painter().add(Shape::Noop);
    let mut button = IconButton::command(icon, tile.command.clone()).glyphs(GlyphRole::ToolRail);
    if let Some(label) = tile.label {
        button = button.label(tr(label)).tooltip(tr(label));
    }
    let rect = button.show(ui).response.rect;
    if let Some((tone, _)) = tile.tone {
        ui.painter().set(ground, Shape::rect_filled(rect, 0.0, rgba_color(tone)));
    }
    ui.add_space(SEAM);
}

/// The "more" button of a folded group: two arrows, named `label`.
fn more_button(ui: &mut Ui, label: &'static str, popup: PopupKind) -> egui::Response {
    IconButton::new(IconSpec::svg(IconId::new("caret-double-right-bold"))).label(label).tooltip(label).popup(popup).show(ui).response
}

/// The tiles the strip has no room for, as a menu of their commands.
fn more_tiles(ui: &mut Ui, tiles: &[Tile]) {
    let label = tr("More nodes");
    let button = more_button(ui, label, PopupKind::Menu);
    Menu::new(label).opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        for tile in tiles {
            let mut item = MenuItem::command(tile.command.clone()).icon(IconSpec::svg(IconId::new(tile.icon)));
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

/// The grip that starts a group: three lines as high as the row.
fn grip(ui: &mut Ui, colors: &ToolbarColors) {
    let height = Env::of(ui).tokens.size.control.md;
    let (rect, _) = ui.allocate_exact_size(vec2(GRIP, height), Sense::hover());
    for line in 0..3 {
        let at = rect.left_top() + vec2(1.0 + 2.0 * line as f32, 0.0);
        ui.painter().rect_filled(Rect::from_min_size(at, vec2(1.0, height)), 0.0, rgba_color(colors.grip()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARENT: (f32, f32) = (270.0, 120.0);
    const ALIGN: (f32, f32) = (330.0, 110.0);

    /// Guards the folding order and the row's width: a group folds only when the row needs it, and what is left fits.
    #[test]
    fn a_narrow_row_folds_the_alignment_tools_then_the_parent_size_then_tiles() {
        let at = |width| plan(width, 32, 25.0, Some(PARENT), Some(ALIGN));
        let (wide, less, narrow, tight) = (at(1500.0), at(1250.0), at(1050.0), at(700.0));
        assert!(wide.align_whole && wide.parent_whole && wide.tiles == 32);
        assert!(!less.align_whole && less.parent_whole && less.tiles == 32);
        assert!(!narrow.parent_whole && narrow.tiles == 32);
        assert!(tight.tiles > 0 && tight.tiles < 32);
        assert!(GRIP + (tight.tiles + 1) as f32 * 25.0 + PARENT.1 + ALIGN.1 <= 700.0, "the tiles and their More button fit beside the folded groups");
        assert_eq!(at(0.0).tiles, 0);
    }
}
