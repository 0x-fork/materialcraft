use super::toolbar_colors::ToolbarColors;
use crate::{MaterialCraftApp, i18n::tr};
use craft_behavior::DocKey;
use craft_behavior::IconId;
use craft_theme::{ControlSize, Variant};
use craft_ui::dialog::{Alert, HostedAlert};
use craft_ui::runtime::env::WindowKey;
use craft_ui::runtime::focus::{self, FocusTarget};
use craft_ui::shell::WindowDialogs;
use craft_ui::{
    bars::{Bar, BarItem, BarItems, BarKind, BreadcrumbBar, ItemDisplay},
    buttons::{ActiveLook, IconButton, PopupMark, ToggleButton},
    canvas::{ViewCommands, ViewRequest},
    choice::Checkbox,
    contract::{Bind, Entry, Gap, PadEdges, PopupKind, Props as _, Show as _, ShowContainer as _, TooltipSpec, Trigger, overlay::Anchor},
    display::{Divider, Shade, Text},
    layout_components::Row,
    menu::{Menu, MenuItem},
    pickers::Select,
    primitives::IconSpec,
    runtime::{commands::CommandRef, env::Env},
    style::{DataColor, GlyphRole, StyleCx, rgba_color},
    text::TextField,
};
use materialcraft_engine::core::{DEFAULT_PARENT_SIZE, MAX_SIZE_LOG2, MIN_SIZE_LOG2};
use serde_json::json;

/// The align and distribute modes of the alignment tools, in the toolbar's order.
pub(super) const ALIGN_MODES: [&str; 8] = ["left", "hcenter", "right", "top", "vcenter", "bottom", "hdistribute", "vdistribute"];

/// The row 1 tool after Link creation mode MaterialCraft has no feature for yet: (tooltip, icon). It shows disabled,
/// its tooltip saying so.
const UNAVAILABLE_MIDDLE: (&str, &str) = ("Rectangle links", "route_elbow");

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let function = app.function_editor.is_some();
    let pattern = !function && crate::pattern::active(app);
    let selection = selection(app, function, pattern);
    let center = crate::annotation::camera(app).center;

    {
        // The tools and the trailing breadcrumb are both held by the bar for the pass, and each runs on its own.
        let shared = std::cell::RefCell::new(&mut *app);
        let _ = Bar::new(tr("Graph tools"), BarKind::Tool)
            .control_size(ControlSize::Md)
            .pad_edges(PadEdges::Inline)
            .trailing(|ui, _| trailing(&mut shared.borrow_mut(), ui, pattern))
            .show(ui, |ui, _| {
                Row::new().show(ui, |ui, _| graph_tools(&mut shared.borrow_mut(), ui));
            });
    }
    if !app.ui.prefs.show_node_toolbar {
        // The Bitmap or SVG menu shows over the quick nodes: hidden with them, it does not wait to open later
        app.graph.import_menu = None;
    }
    let prefs = &app.ui.prefs;
    if !prefs.show_node_toolbar && !prefs.show_parent_toolbar && !prefs.show_align_tools && !prefs.show_thumbs_toolbar {
        return;
    }

    let groups = if function {
        function_items(app)
    } else {
        vec![materialcraft_engine::core::PatternNodeKind::ALL.iter().map(|kind| (kind.native_id(), None)).collect()]
    };
    let mut annotations = vec![
        ("map-pin", CommandRef::with_params("graph.pin.add", json!({"at": [center.x as f32, center.y as f32]})), "Pin"),
        ("note", CommandRef::with_params("graph.comment.add", json!({})), "Comment"),
        ("rect_dashed", CommandRef::with_params("graph.frame.add", annotation_frame(app, &selection)), "Frame"),
    ];
    if !function && !pattern {
        annotations.push((DOT.1, CommandRef::with_params("ui.graph.quickAdd", json!({"def": DOT.0})), "Dot Node"));
        super::quick_strip::show(app, ui, annotations);
        return;
    }
    let shared = std::cell::RefCell::new(&mut *app);
    let bar = Bar::new(tr("Quick nodes"), BarKind::Tool).control_size(ControlSize::Md).pad_edges(PadEdges::Inline);
    // The annotation buttons lead the bar's end group: they are used most, so they stay on the row while the quick
    // nodes before them scroll in a narrow panel
    let _ = bar.trailing(|ui, _| node_tools(&mut shared.borrow_mut(), ui, &annotations)).show(ui, |ui, _| {
        if !shared.borrow().ui.prefs.show_node_toolbar {
            return;
        }
        let items = groups.iter().enumerate().flat_map(|(section, group)| {
            group.iter().map(move |(def, text)| {
                let item = BarItem::new(CommandRef::with_params("ui.graph.quickAdd", json!({"def": def}))).section(section as u16);
                match text {
                    Some(text) => item.display(ItemDisplay::Text).painted(*text),
                    None => item,
                }
            })
        });
        // Tool-sized icons, as large as the Add node menu rows' (review on #347).
        BarItems::new(items.collect()).glyphs(craft_ui::style::GlyphRole::Tool).show(ui);
    });
}

/// The material graph's search field, which Find nodes (`ui.graph.find`, Ctrl+F) focuses.
const SEARCH_FIELD: DocKey = DocKey::new("materialcraft.graph-search");
/// The characters the search field is wide, about 250 points.
const SEARCH_CHARS: u16 = 34;

/// The graph search field at the end of row 1, with its variable list, Node type filter and search options. While it holds text or the
/// filter a type, the nodes that do not match fade on the canvas, as the text is typed (`graph_filter`); the view and the
/// selection stay as they are.
fn graph_search(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    Row::new().gap(Gap::None).show(ui, |ui, _| {
        let found = app.graph.filter.matches().map(std::collections::HashSet::len);
        let mut field = TextField::search(tr("Search in the graph"), Bind::bound(&mut app.graph.filter.text))
            .doc_key(SEARCH_FIELD)
            .placeholder(tr("Search"))
            .width_chars(SEARCH_CHARS)
            .tooltip(tr("Search in the graph a node name, a variable or a UID"));
        if let Some(count) = found {
            // Fading alone would not tell a screen reader what the search found
            field = field.description(format!("{count} {}", tr("matching node(s)")));
        }
        let field = field.show(ui).response.clone();
        variable_menu(app, ui, &field);
    });
    if app.graph.focus_search && focus::request(ui.ctx(), FocusTarget::Doc(SEARCH_FIELD)) {
        app.graph.focus_search = false;
    }

    let types = node_types(app);
    let filtered = app.graph.filter.kind.is_some();
    let label = tr("Node type");
    let button = IconButton::new(IconSpec::svg(IconId::new("funnel-fill")))
        .label(label)
        .tooltip(label)
        .selected(filtered)
        .popup(PopupKind::Menu)
        .popup_mark(PopupMark::Menu)
        .glyphs(GlyphRole::ToolRail)
        .show(ui);
    Menu::new(label).values().opened_by(&button.response, Trigger::Press).show(ui, |ui, _| {
        if MenuItem::new(tr("All node types")).radio_mark(!filtered).show(ui).ran {
            app.graph.filter.kind = None;
        }
        for (def, name) in &types {
            if MenuItem::new(name.clone()).radio_mark(app.graph.filter.kind.as_deref() == Some(def)).show(ui).ran {
                app.graph.filter.kind = Some(def.clone());
            }
        }
    });
    let options = tr("Search options");
    let button = menu_button(ui, tool_icon("list-bold"), options);
    Menu::new(options).opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        let prefs = &mut app.ui.prefs;
        for (text, on) in [("Search in recursive mode", &mut prefs.search_recursive), ("Search in fuzzy mode", &mut prefs.search_fuzzy)] {
            if MenuItem::new(tr(text)).check(*on).show(ui).ran {
                *on = !*on;
            }
        }
    });
}

/// The arrow at the search field's end, which Alt+Down in the field presses too, and the list it opens: the variables
/// the graph's nodes can read. A pick becomes the search.
fn variable_menu(app: &mut MaterialCraftApp, ui: &mut egui::Ui, field: &egui::Response) {
    let label = tr("Variables");
    let arrow = IconButton::new(tool_icon("caret-down-bold")).label(label).tooltip(label).popup(PopupKind::Menu).variant(Variant::SECONDARY).show(ui);
    if arrow.clicked() || field.has_focus() && ui.input_mut(|input| input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown)) {
        app.graph.variables_open = !app.graph.variables_open;
    }
    if !app.graph.variables_open {
        return;
    }

    let mut open = true;
    let shown = Menu::new(label).opened_by(&arrow.response, Trigger::Manual).open(Bind::bound(&mut open)).show(ui, |ui, _| {
        for name in materialcraft_engine::graph_variables(&app.session) {
            if MenuItem::new(name.clone()).show(ui).ran {
                app.graph.filter.text = name;
            }
        }
    });
    app.graph.variables_open = open && shown.output.closed.is_none();
}

/// The node types of the open graph, by their names, for the Node type filter.
fn node_types(app: &MaterialCraftApp) -> Vec<(String, String)> {
    let Ok(graph) = app.session.graph() else { return Vec::new() };
    let mut types: Vec<(String, String)> = graph
        .nodes
        .iter()
        .map(|node| {
            // The filter keeps a definition's nodes, so its entry carries the definition's name (every graph instance
            // shares one), not one node's
            let name = materialcraft_engine::nodes::find(&node.def).map(|definition| tr(definition.label).to_string());
            (node.def.clone(), name.unwrap_or_else(|| node.def.clone()))
        })
        .collect();
    types.sort_by(|a, b| a.1.cmp(&b.1));
    types.dedup_by(|a, b| a.0 == b.0);
    types
}

/// The Bitmap or SVG quick button's menu, at the pointer that pressed it: the node's image comes from a file, or from a
/// new resource.
pub(super) fn import_menu(app: &mut MaterialCraftApp, ui: &mut egui::Ui, strip: &egui::Response) {
    let Some(vector) = app.graph.import_menu else { return };
    let mut open = true;
    let mut from_file = false;
    let shown = Menu::new(tr(if vector { "SVG" } else { "Bitmap" }))
        .opened_by(strip, Trigger::Manual)
        .open(Bind::bound(&mut open))
        .anchor(Anchor::Pointer)
        .show(ui, |ui, _| {
            from_file = MenuItem::new(tr("From file...")).show(ui).ran;
            let _ = MenuItem::new(format!("{} ({})", tr("From new resource..."), tr("Not available yet"))).enabled(false).show(ui);
        });
    if from_file || !open || shown.output.closed.is_some() {
        app.graph.import_menu = None;
    }
    if from_file {
        crate::windows::import_node(app, vector);
    }
}

/// A disabled tool: its tooltip names it and says it is not available yet.
fn unavailable(ui: &mut egui::Ui, (tooltip, icon): (&'static str, &'static str)) {
    let name = tr(tooltip);
    IconButton::new(IconSpec::svg(IconId::new(icon)))
        .label(name)
        .tooltip(TooltipSpec::new(name).disabled_text(tr("Not available yet")))
        .glyphs(GlyphRole::ToolRail)
        .enabled(false)
        .show(ui);
}

/// Row 1, in the reference order: frame, zoom, the view and display tools, the toolbar toggles and the graph tools.
fn graph_tools(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let icon = |name: &'static str| IconSpec::svg(IconId::new(name));
    let frame = tr("Focus the view on the selection or on the whole scene if the selection is empty");
    if IconButton::new(icon("corners-out-bold")).label(frame).tooltip(frame).glyphs(GlyphRole::ToolRail).show(ui).clicked() {
        // The whole scene, frames included, without a selection; the selected nodes with one
        let function = app.function_editor.is_some();
        let pattern = !function && crate::pattern::active(app);
        let fit = if selection(app, function, pattern).is_empty() { ViewCommands::FitOnScreen } else { ViewCommands::FitLayers };
        super::actions::request_view(app, ViewRequest::Command(fit));
    }
    let zoom = tr("Reset zoom to 1");
    if IconButton::new(icon("zoom-one")).label(zoom).tooltip(zoom).glyphs(GlyphRole::ToolRail).show(ui).clicked() {
        super::actions::request_view(app, ViewRequest::Command(ViewCommands::ActualPixels));
    }
    let export = tr("Export the full graph view at 1:1 resolution");
    IconButton::command(icon("camera-fill"), "ui.graph.exportView").label(export).tooltip(export).glyphs(GlyphRole::ToolRail).show(ui);
    information_menu(app, ui);
    unavailable(ui, ("Highlight flow", "flow-arrow-bold"));
    let prefs = &mut app.ui.prefs;
    toolbar_toggle(ui, "Node toolbar", "tree-structure-fill", &mut prefs.show_node_toolbar);
    toolbar_toggle(ui, "Parent toolbar", "resize-fill", &mut prefs.show_parent_toolbar);
    link_mode_menu(ui);
    unavailable(ui, UNAVAILABLE_MIDDLE);
    reset_menu(app, ui);
    tools_menu(app, ui);
    toolbar_toggle(ui, "Thumbs toolbar", "image-square-fill", &mut app.ui.prefs.show_thumbs_toolbar);
    remove_unused_menu(app, ui);
    toolbar_toggle(ui, "Node alignment tools", "hash-straight-bold", &mut app.ui.prefs.show_align_tools);
}

/// A row-1 toggle that shows or hides a group of row 2, named and tooltipped `label`.
fn toolbar_toggle(ui: &mut egui::Ui, label: &'static str, icon: &'static str, shown: &mut bool) {
    let label = tr(label);
    ToggleButton::new(label, Bind::bound(shown))
        .icon(IconSpec::svg(IconId::new(icon)))
        .icon_only()
        .active_look(ActiveLook::Pressed)
        .tooltip(label)
        .glyphs(GlyphRole::ToolRail)
        .show(ui);
}

/// A row-1 icon.
fn tool_icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(IconId::new(name))
}

/// A row-1 button that opens its menu, an arrow at its corner: `icon`, named and tooltipped `label`.
fn menu_button(ui: &mut egui::Ui, icon: IconSpec<'static>, label: &'static str) -> egui::Response {
    let button = IconButton::new(icon).label(label).tooltip(label).popup(PopupKind::Menu).popup_mark(PopupMark::Menu).glyphs(GlyphRole::ToolRail);
    button.show(ui).response
}

/// A menu entry MaterialCraft has no feature for yet: disabled, its text saying so.
fn soon(ui: &mut egui::Ui, text: &str) {
    let _ = MenuItem::new(format!("{} ({})", tr(text), tr("Not available yet"))).enabled(false).show(ui);
}

/// Information: what the graph's node cards show.
fn information_menu(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let label = tr("Information");
    let button = menu_button(ui, tool_icon("info-bold"), label);
    Menu::new(label).opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        let prefs = &mut app.ui.prefs;
        for (text, on) in [
            ("Display connector name", &mut prefs.display_connector_names),
            ("Display node format", &mut prefs.display_node_format),
            ("Display timings", &mut prefs.display_timings),
        ] {
            if MenuItem::new(tr(text)).check(*on).show(ui).ran {
                *on = !*on;
            }
        }
        soon(ui, "Display node badges");
        Divider::horizontal().show(ui);
        let _ = MenuItem::heading(tr("Limit text scaling when zooming out")).show(ui);
        for text in ["Frames titles", "Pins", "Portals names"] {
            soon(ui, text);
        }
    });
}

/// Link creation mode: wires are made the Standard way; the Material and Compact material modes show as not
/// available yet until how they differ is known.
fn link_mode_menu(ui: &mut egui::Ui) {
    let label = tr("Link creation mode");
    let colors = StyleCx::of_env(ui.ctx(), &Env::of(ui)).token_group::<ToolbarColors>();
    let button = menu_button(ui, tool_icon("line-segment-bold").data_color(DataColor::new(rgba_color(colors.link()))), label);
    Menu::new(label).values().opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        let _ = MenuItem::new(tr("Standard")).radio_mark(true).show(ui);
        soon(ui, "Material");
        soon(ui, "Compact material");
    });
}

/// Reset: Reset all drops the computed node images and timings and computes the graph again
/// (`graph.resetComputed`); Reset timings shows as not available yet until what it resets is known.
fn reset_menu(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let label = tr("Reset");
    let button = menu_button(ui, tool_icon("timer-bold"), label);
    let mut reset = false;
    let graph = app.session.graph().is_ok();
    Menu::new(label).opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        reset = MenuItem::new(tr("Reset all")).enabled(graph).show(ui).ran;
        soon(ui, "Reset timings");
    });
    if reset {
        app.run("graph.resetComputed", json!({}));
    }
}

/// Whether the open editor shows a material graph, the graph the clean-up commands work on.
fn material_graph(app: &MaterialCraftApp) -> bool {
    app.function_editor.is_none() && !crate::pattern::active(app) && app.session.graph().is_ok_and(|graph| graph.function.is_none())
}

/// Remove unused nodes: the nodes that feed no output, in this graph only or also in its parameter functions
/// (`graph.removeUnused`). A message box tells how many went; the Console lists them.
fn remove_unused_menu(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let label = tr("Remove unused nodes");
    let button = menu_button(ui, tool_icon("broom-fill"), label);
    let material = material_graph(app);
    let mut functions = None;
    Menu::new(label).opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        let _ = MenuItem::heading(label).show(ui);
        if MenuItem::new(tr("This graph only")).enabled(material).show(ui).ran {
            functions = Some(false);
        }
        if MenuItem::new(tr("This graph and parameter functions")).enabled(material).show(ui).ran {
            functions = Some(true);
        }
    });
    if let Some(functions) = functions
        && let Some(removed) = app.run("graph.removeUnused", json!({"functions": functions}))
    {
        let count = removed["nodes"].as_u64().unwrap_or(0) + removed["functionNodes"].as_u64().unwrap_or(0);
        let message = format!("{count} {}", tr("node(s) removed from this graph. See Console for details."));
        let alert = HostedAlert::new(Alert::new(tr("Clean graph(s)"), message));
        WindowDialogs::of(ui.ctx(), &WindowKey::main()).with(|host| {
            host.open(alert);
        });
    }
}

/// Tools: the graph's export and clean-up entries; those MaterialCraft has no feature for yet show disabled.
fn tools_menu(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let label = tr("Tools");
    let button = menu_button(ui, tool_icon("wrench-fill"), label);
    let material = material_graph(app);
    let (mut clean, mut reexport, mut psd) = (false, false, false);
    Menu::new(label).opened_by(&button, Trigger::Press).show(ui, |ui, _| {
        // Clean removes the nodes that feed no output, as Remove unused nodes > This graph only does, without a message
        clean = MenuItem::new(tr("Clean")).enabled(material).show(ui).ran;
        Divider::horizontal().show(ui);
        if MenuItem::new(tr("Export outputs...")).show(ui).ran {
            crate::menus::invoke(app, &ui.ctx().clone(), "ui.export");
        }
        if MenuItem::new(tr("Reexport outputs")).enabled(material).show(ui).ran {
            reexport = true;
        }
        Divider::horizontal().show(ui);
        if MenuItem::new(tr("Export layered PSD...")).enabled(material).show(ui).ran {
            psd = true;
        }
    });
    if clean {
        app.run("graph.removeUnused", json!({"functions": false}));
    }
    if reexport {
        crate::export::reexport(app);
    }
    if psd {
        super::psd_export::open(app);
    }
}

/// The end of row 2 in the Function and FX-Map editors, each group while its row-1 toggle shows it: the annotation
/// buttons (Node toolbar), the alignment tools (Node alignment tools), then the node image cache (Thumbs toolbar).
fn node_tools(app: &mut MaterialCraftApp, ui: &mut egui::Ui, annotations: &[(&'static str, CommandRef, &'static str)]) {
    Row::new().show(ui, |ui, _| {
        if app.ui.prefs.show_node_toolbar {
            for (icon, command, label) in annotations {
                IconButton::command(IconSpec::svg(IconId::new(icon)), command.clone()).label(tr(label)).tooltip(tr(label)).glyphs(GlyphRole::Tool).show(ui);
            }
        }
        if app.ui.prefs.show_align_tools {
            stack_checkbox(app, ui);
            alignment_tools(ui);
        }
        if app.ui.prefs.show_thumbs_toolbar {
            node_image_cache(ui);
        }
    });
}

/// Stack: whether the alignment tools, and their shortcuts, move the nodes that would overlap apart.
pub(super) fn stack_checkbox(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let tooltip = tr("When enabled, nodes that would overlap when aligned will neatly stack.");
    let _ = Checkbox::new(Bind::bound(&mut app.ui.prefs.align_stack)).label(tr("Stack")).tooltip(tooltip).show(ui);
}

/// The align, distribute and snap buttons, in the toolbar's order; Snap to the grid stands apart.
fn alignment_items() -> Vec<BarItem> {
    let align = ALIGN_MODES.iter().map(|mode| BarItem::new(CommandRef::with_params("graph.align", json!({"mode": mode}))));
    align.chain(std::iter::once(BarItem::new(CommandRef::new("ui.graph.snapToGrid")).label(tr("Snap to the grid")))).collect()
}

/// The Stack checkbox and the alignment tools as the folded group's panel shows them: three buttons a row, the first
/// beside Stack.
pub(super) fn alignment_panel(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    const PER_ROW: usize = 3;
    let mut items = alignment_items();
    let rest = items.split_off(1);
    Row::new().show(ui, |ui, _| {
        stack_checkbox(app, ui);
        BarItems::new(items.clone()).glyphs(GlyphRole::Tool).show(ui);
    });
    for row in rest.chunks(PER_ROW) {
        BarItems::new(row.to_vec()).glyphs(GlyphRole::Tool).show(ui);
    }
}

/// The align, distribute and snap buttons in one row.
pub(super) fn alignment_tools(ui: &mut egui::Ui) {
    let mut items = alignment_items();
    if let Some(snap) = items.pop() {
        items.push(snap.section(1));
    }
    BarItems::new(items).glyphs(GlyphRole::Tool).show(ui);
}

/// What the cache setting changes is not known yet: it shows ticked, as it starts, and stays disabled.
pub(super) fn node_image_cache(ui: &mut egui::Ui) {
    let cache = tr("Enable node image cache");
    let tooltip = TooltipSpec::new(cache).disabled_text(tr("Not available yet"));
    let _ = Checkbox::new(Bind::given(true)).label(cache).tooltip(tooltip).enabled(false).show(ui);
}

fn selection(app: &MaterialCraftApp, function: bool, pattern: bool) -> Vec<u64> {
    if pattern {
        app.pattern_editor.as_ref().map(|editor| editor.selection.iter().copied().map(u64::from).collect()).unwrap_or_default()
    } else if function {
        app.function_editor.as_ref().map(|editor| editor.selection.iter().copied().map(u64::from).collect()).unwrap_or_default()
    } else {
        app.session.selection.iter().map(|id| id.0).collect()
    }
}

fn trailing(app: &mut MaterialCraftApp, ui: &mut egui::Ui, pattern: bool) {
    Row::new().show(ui, |ui, _| {
        if super::subgraph_navigation::can_return(app) {
            IconButton::command(IconSpec::svg(IconId::new("return_parent")), "ui.graph.parent").label(crate::i18n::tr("Return to parent graph")).show(ui);
            let crumbs = super::subgraph_navigation::crumbs(app);
            let picked = BreadcrumbBar::new(crate::i18n::tr("Graph path"), &crumbs).show(ui).picked;
            if let Some(steps) = picked {
                super::subgraph_navigation::back(app, steps);
            }
        }
        if pattern && app.pattern_editor.as_ref().and_then(|editor| editor.current(app)).is_some_and(|graph| graph.root.is_none()) {
            Text::new(crate::i18n::tr("Set a node as the root")).show(ui);
        }
        if !pattern && app.function_editor.is_none() {
            graph_search(app, ui);
        }
    });
}

pub(super) fn parent_size(app: &mut MaterialCraftApp, ui: &mut egui::Ui) {
    let Ok(graph) = app.session.graph() else { return };
    // A size read from a file may lie past the largest entry; it shows as the largest
    let [width, height] = graph.size.map(|level| level.min(MAX_SIZE_LOG2));
    let entries: Vec<_> = (MIN_SIZE_LOG2..=MAX_SIZE_LOG2).map(|level| Entry::new(level, (1u32 << level).to_string())).collect();
    Row::new().show(ui, |ui, _| {
        Text::new(tr("Parent size:")).shade(Shade::Muted).show(ui);
        let linked = app.ui.parent_size_linked;
        let picked = Select::new(tr("Parent width"), Bind::given(width), &entries).show(ui).events;
        let _ = crate::edit_commit::send(app, &picked, "graph.size", |value| json!({"log2": [*value, if linked { *value } else { height }]}));

        let icon = |name: &'static str| IconSpec::svg(IconId::new(name));
        ToggleButton::new(tr("Lock parent width and height"), Bind::bound(&mut app.ui.parent_size_linked))
            .icon(icon(if linked { "lock" } else { "lock_open" }))
            .icon_only()
            .tooltip(tr("Keep the width and height the same"))
            .show(ui);
        if !linked && app.ui.parent_size_linked && width != height {
            crate::edit_commit::run_alone(app, "graph.size", json!({"log2": [width, width]}));
        }
        let picked = Select::new(tr("Parent height"), Bind::given(height), &entries).show(ui).events;
        let _ = crate::edit_commit::send(app, &picked, "graph.size", |value| json!({"log2": [if linked { *value } else { width }, *value]}));
        let reset = tr("Reset to default value");
        if IconButton::new(icon("undo")).label(reset).tooltip(reset).show(ui).clicked() && [width, height] != [DEFAULT_PARENT_SIZE.ilog2(); 2] {
            crate::edit_commit::run_alone(app, "graph.size", json!({"width": DEFAULT_PARENT_SIZE, "height": DEFAULT_PARENT_SIZE}));
        }
    });
}

/// A quick node's toolbar item: its node, and the short text its button paints where it shows no icon.
type QuickItem = (&'static str, Option<&'static str>);

fn function_items(app: &MaterialCraftApp) -> Vec<Vec<QuickItem>> {
    use crate::function::library::QuickFace;
    let available = crate::function::library::available_operations(app);
    let item = |(operation, face): &(&'static str, QuickFace)| {
        available.contains(operation).then_some((*operation, if let QuickFace::Text(text) = face { Some(*text) } else { None }))
    };
    crate::function::library::QUICK.iter().map(|group| group.iter().filter_map(item).collect()).collect()
}

fn annotation_frame(app: &MaterialCraftApp, selection: &[u64]) -> serde_json::Value {
    if selection.is_empty() {
        return json!({});
    }
    let picked: std::collections::HashSet<_> = selection.iter().copied().collect();
    let bounds = app.graph.rects.iter().filter(|(id, _)| picked.contains(&id.0)).fold(egui::Rect::NOTHING, |bounds, (_, rect)| bounds.union(*rect));
    if !bounds.is_finite() {
        return json!({});
    }
    let view = crate::annotation::camera(app);
    let start = view.to_doc(bounds.min);
    let size = bounds.size() / view.zoom as f32;
    json!({"rect": [start.x as f32 - 24.0, start.y as f32 - 44.0, size.x + 48.0, size.y + 68.0]})
}

/// The quick atomic nodes and their icons, by toolbar section, in the reference toolbar's order; the command catalog
/// reads it too.
pub(crate) const ATOMIC_QUICK: &[&[(&str, &str)]] = &[
    &[
        ("pixel_processor", "checkerboard-fill"),
        ("value_processor", "wave-sine-bold"),
        ("fx_map", "squares-four-fill"),
        ("channels_shuffle", "shuffle-bold"),
        ("grayscale_conversion", "drop-half-fill"),
        ("blend", "subtract-square-fill"),
        ("curve", "chart-line-bold"),
        ("levels", "chart-bar-fill"),
        ("hsl", "circle-half-tilt-fill"),
        ("gradient_map", "gradient-bold"),
        ("gradient_dynamic", "arrow-square-down-fill"),
        ("warp", "waves-bold"),
        ("directional_warp", "arrow-square-up-right-bold"),
        ("transformation", "bounding-box-bold"),
        ("normal", "sphere-fill"),
        ("bitmap", "image-bold"),
        ("text", "text-a-underline-bold"),
        ("svg", "bezier-curve-fill"),
        ("uniform", "paint-bucket-fill"),
        ("emboss", "stamp-fill"),
        ("blur", "drop-fill"),
        ("directional_blur", "wind-bold"),
        ("sharpen", "triangle-fill"),
        ("distance", "ruler-bold"),
    ],
    &[("input_color", "palette-fill"), ("input_grayscale", "circle-half-fill"), ("input_value", "hash-bold"), ("output", "sign-out-bold")],
];

/// The dot node of the Dot Node button, after the annotation buttons, with its icon.
pub(crate) const DOT: (&str, &str) = ("dot", "dot-outline");

/// Whether `def` is a quick node of the material graph toolbar: one of [`ATOMIC_QUICK`] or the [`DOT`].
pub(crate) fn is_quick(def: &str) -> bool {
    def == DOT.0 || ATOMIC_QUICK.iter().any(|group| group.iter().any(|(id, _)| *id == def))
}
