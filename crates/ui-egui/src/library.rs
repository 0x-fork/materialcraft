//! The library, laid out as the reference's: a category tree on the left (Favorites, the library's categories and
//! sub-categories, and the user's own folders and filters) under its own toolbar, and the matching entries as tiles
//! or a list on the right under the search toolbar: a grip, the search field, Filter by type and the favourite star at
//! the start, the view menu and Toggle icon label at the end. The editor strip under both panes shows the selected
//! row, and edits the user's folders and filters. Drag an entry into the graph, or double-click it to add it. Entries
//! the open graph can't take, and library nodes MaterialCraft doesn't have yet, are dimmed.

use std::collections::HashMap;

use std::sync::Arc;

use craft_behavior::dock::SplitSize;
use craft_behavior::{Axis, ColumnKey, ColumnWidth, DisplayOrder, EditEvent, IconId, ItemSource, Selection, SelectionChange};
use craft_theme::variant::Tone;
use craft_theme::{Rgba, Tokens};
use craft_ui::bars::{Bar, BarKind};
use craft_ui::buttons::{IconButton, PopupMark};
use craft_ui::contract::{
    ActivateOn, Bind, CollectionEvent, ColumnEvent, ColumnSort, ColumnSpec, Gap, LeadSource, ListDrag, PopupKind, Props as _, SelectMode, Show as _,
    ShowCollection as _, ShowContainer as _, SizeLimits, Sizing, Trigger,
};
use craft_ui::display::{Divider, Icon};
use craft_ui::docking::tree::FrameRules;
use craft_ui::docking::{SplitArea, SplitFramesCx as _};
use craft_ui::layout::RowAlign;
use craft_ui::layout_components::{Row, Stack};
use craft_ui::list::{List, ListRow, RowInk, ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::primitives::{ContentPainterCx, IconSpec, Priority, StrokeWidth, TextureState, ThumbPaint, ThumbRequest};
use craft_ui::runtime::env::Env;
use craft_ui::style::{DataColor, Ink, StyleCx, SurfaceKind, TokenGroup, rgba_color};
use craft_ui::text::TextField;
use craft_ui::tile_grid::{BadgeKind, BadgeSlot, CaptionPlace, CaptionType, GridZoom, Tile, TileBadge, TileGrid, TileStatus};
use egui::{Rect, Response, Ui, vec2};
use materialcraft_engine::node_library::CATEGORIES;
use materialcraft_engine::{LibraryCanvas, LibraryEntry, LibraryItem};

use crate::MaterialCraftApp;
use crate::function::library::FunctionLibraryDrag;
use crate::graph::{LibraryDrag, node_colors::NodeColors};
use crate::i18n::{tr, trf};
use crate::state::LibraryIcons;
use crate::thumbs::{LibraryThumb, Thumbs};

mod editor_strip;
mod filter_rule;
mod library_target;
mod library_types;
mod library_user_items;
mod row_tile;
mod rule_field;
mod rule_match;
mod rule_scope;
mod tree_actions;
mod user_item;
mod user_item_kind;

pub use filter_rule::FilterRule;
pub(crate) use library_target::LibraryTarget;
pub use library_types::LibraryTypes;
pub use library_user_items::{LibraryUserItems, USER_PREFIX};
pub use rule_field::RuleField;
pub use rule_match::RuleMatch;
pub use rule_scope::RuleScope;
pub use user_item::UserItem;
pub use user_item_kind::UserItemKind;

/// The category key of the Favorites row
pub(crate) const FAVORITES: &str = "@favorites";

/// The panes of the library's split area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LibraryPane {
    /// The category tree.
    Tree,
    /// The entries as tiles or rows.
    Tiles,
}

/// The accent of an entry's tile by category: data colours, one set for every theme.
#[derive(Clone, Debug, TokenGroup)]
#[group(path = "materialcraft.library")]
pub(crate) struct CategoryColors {
    /// Graph items, atomic and FX-Map nodes, and anything unknown.
    neutral: Rgba,
    /// Functions and values.
    function: Rgba,
    /// Pattern generators.
    pattern: Rgba,
    /// Noise generators.
    noise: Rgba,
    /// Filters.
    filter: Rgba,
    /// Material filters and PBR materials.
    material: Rgba,
    /// Mesh-based generators.
    mesh: Rgba,
    /// Spline and path tools.
    spline: Rgba,
    /// 3D view tools.
    view: Rgba,
}

impl CategoryColors {
    /// The group's values; the same for every theme.
    fn derive(_: &Tokens) -> Self {
        Self {
            neutral: Rgba::rgb(0x5c, 0x62, 0x6e),
            function: Rgba::rgb(0x4a, 0x5a, 0x8a),
            pattern: Rgba::rgb(0xb3, 0x5a, 0x2c),
            noise: Rgba::rgb(0xa8, 0x3c, 0x34),
            filter: Rgba::rgb(0x3b, 0x7f, 0x4c),
            material: Rgba::rgb(0x3a, 0x66, 0xb0),
            mesh: Rgba::rgb(0x7a, 0x4f, 0x9e),
            spline: Rgba::rgb(0x2f, 0x86, 0x8a),
            view: Rgba::rgb(0x8a, 0x76, 0x2f),
        }
    }

    /// The accent of an entry category.
    fn of(&self, category: &str) -> Rgba {
        match category.split('/').next().unwrap_or("") {
            "Function nodes" | "Functions" | "MCF functions" | "Values" => self.function,
            "Texture generators" if category.ends_with("Patterns") => self.pattern,
            "Texture generators" => self.noise,
            "Filters" => self.filter,
            "Material filters" | "PBR materials" => self.material,
            "Mesh-based generators" => self.mesh,
            "Spline & Path tools" => self.spline,
            "3D view" => self.view,
            _ => self.neutral,
        }
    }
}

/// The icon of a tree row: a user filter's funnel, a user folder's folder, else the category's own.
fn tree_icon(app: &MaterialCraftApp, key: &str) -> IconId {
    match app.ui.library_user.get(key) {
        Some(item) if item.is_filter() => IconId::new("funnel"),
        Some(_) => IconId::new("folder"),
        None => category_icon(key),
    }
}

/// Choose the icon for a known category or fall back to a folder.
fn category_icon(category: &str) -> IconId {
    IconId::new(match category {
        FAVORITES => "star",
        "Graph items" => "flow-arrow",
        "Atomic nodes" => "web_colors",
        "FX-Map nodes" | "Material filters/Effects" => "sparkles",
        "Function nodes" => "function",
        "Texture generators" => "dice-five",
        "Texture generators/Noises" => "cloud",
        "Texture generators/Patterns" => "checkerboard",
        "Filters" => "adjustments",
        "Filters/Adjustments" => "circle-half-tilt",
        "Filters/Blending" | "Material filters/Blending" => "blend",
        "Filters/Blurs" => "droplet",
        "Filters/Channels" => "layers",
        "Filters/Effects" => "wand",
        "Filters/Normal map" => "compass",
        "Filters/Tiling" => "grid",
        "Filters/Transforms" | "Material filters/Transforms" => "bounding-box",
        "Material filters" => "sphere",
        "Material filters/1-click" => "cursor-click",
        "Material filters/PBR utilities" => "wrench",
        "Material filters/Scan processing" => "scan",
        "Mesh-based generators" => "pentagon",
        "Mesh-based generators/Mask generators" => "cube-transparent",
        "Mesh-based generators/Weathering" => "cloud-rain",
        "Mesh-based generators/Utilities" => "toolbox",
        "Spline & Path tools" | "Spline & Path tools/Spline tools" => "spline",
        "Spline & Path tools/Path tools" => "path",
        "MCF functions" => "math-operations",
        "Functions" => "wave-sine",
        "3D view" => "globe",
        "3D view/HDRI environments" => "globe-hemisphere-west",
        "3D view/HDRI tools" => "sun",
        "PBR materials" => "contrast",
        "Values" => "hash",
        _ => match category.split('/').next().unwrap_or("") {
            "Function nodes" | "MCF functions" | "Values" => "open",
            "Functions" => "wave-sine",
            "PBR materials" => "circle",
            _ => "folder",
        },
    })
}

/// The icon of an entry without a picture: its own for the graph items, else its category's.
fn entry_icon(entry: &LibraryEntry) -> IconId {
    match &entry.item {
        LibraryItem::Comment => IconId::new("note"),
        LibraryItem::Frame => IconId::new("artboard"),
        LibraryItem::Pin => IconId::new("pin"),
        LibraryItem::Node { def } if def == "dot" => IconId::new("dot-outline"),
        _ => category_icon(&entry.category),
    }
}

/// The library's entries for the open session; the session shares one list until its packages change.
pub(crate) fn entries(app: &mut MaterialCraftApp) -> Arc<Vec<LibraryEntry>> {
    app.session.library_entries()
}

/// The size of a tile's picture in each view, in points, as the reference sizes them: Large and Medium pictures with
/// their names under them, Small and Tiny cells with the name painted beside the picture, in columns. Without labels
/// a Small or Tiny cell is the picture alone.
fn picture_size(icons: LibraryIcons, labels: bool) -> egui::Vec2 {
    match (icons, labels) {
        (LibraryIcons::Large, _) => vec2(100.0, 100.0),
        (LibraryIcons::Medium, _) => vec2(52.0, 52.0),
        (LibraryIcons::Small, true) => vec2(150.0, 34.0),
        (LibraryIcons::Small, false) => vec2(30.0, 30.0),
        (LibraryIcons::Tiny, true) => vec2(146.0, 20.0),
        (LibraryIcons::Tiny, false) => vec2(20.0, 20.0),
    }
}

/// Whether the view paints each name beside its picture.
fn names_beside(icons: LibraryIcons) -> bool {
    matches!(icons, LibraryIcons::Small | LibraryIcons::Tiny)
}

/// The grid of library tiles, before its entries and events, sized for `icons`; `labels` is the Toggle icon label
/// setting.
fn tile_grid<'a>(icons: LibraryIcons, labels: bool) -> TileGrid<'a, String> {
    let size = picture_size(icons, labels);
    // A thumbnail side is at most `ThumbPoints::MAX`: a wider Small or Tiny cell zooms past it
    let base = size.x.min(f32::from(ThumbPoints::MAX));
    let grid = TileGrid::<String>::new(tr("Library entries"))
        .thumb_size(ThumbSize::Custom(ThumbPoints::new(base.round() as u16)))
        .zoom(GridZoom::Fixed(f64::from(size.x / base)))
        .aspect(size.x / size.y);
    if labels && !names_beside(icons) { grid.name_lines(2).caption_type(CaptionType::Body) } else { grid.caption(CaptionPlace::None) }
}

/// The room the library's panes need: the tree one control wide, the tiles one tile column.
fn pane_minimums(ui: &Ui, icons: LibraryIcons, labels: bool) -> (f32, f32) {
    let env = Env::of(ui);
    let control = StyleCx::of_env(ui.ctx(), &env).control().height;
    (control, tile_grid(icons, labels).column_width(ui))
}

/// Draw the shared library tree and search results for the active editor, with the editor strip of the selected row
/// under both panes while it is open.
///
/// Every pass applies only the events its own widgets reported, so a second pass in a frame adds nothing twice.
pub fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let target = Arc::new(LibraryTarget::of(app));
    let all = entries(app);
    // A category saved under its old name keeps working
    let current = materialcraft_engine::node_library::current_category(&app.ui.library_category);
    if current != app.ui.library_category {
        app.ui.library_category = current.to_owned();
    }

    // The panes take what the editor strip leaves
    Stack::new().fill().show(ui, |ui, _| {
        Stack::new().fill().show(ui, |ui, _| panes(app, ui, &all, &target));
        if app.ui.library_editor && !app.ui.library_category.is_empty() {
            editor_strip::show(app, ui);
        }
    });
}

/// The category tree and the tiles side by side, split by a divider the user drags.
fn panes(app: &mut MaterialCraftApp, ui: &mut Ui, all: &Arc<Vec<LibraryEntry>>, target: &Arc<LibraryTarget>) {
    let (tree_min, tiles_min) = pane_minimums(ui, app.ui.prefs.library_icons, app.ui.prefs.library_labels);
    let room = ui.available_width();
    // Unless dragged, the tree is the reference's width, and in a narrow panel what one column of tiles leaves
    let width = if app.ui.library_tree_width > 0.0 { app.ui.library_tree_width } else { (room - tiles_min).clamp(TREE_LEAST, TREE_WIDTH) };
    let limits = move |pane: &LibraryPane| {
        SizeLimits::at_least(match pane {
            LibraryPane::Tree => vec2(tree_min, 0.0),
            LibraryPane::Tiles => vec2(tiles_min, 0.0),
        })
    };
    let stripless = |_: &LibraryPane| true;
    let rules = FrameRules::new(&limits).stripless(&stripless);
    // The rules read only the two minimums, so their bits are the revision.
    let revision = u128::from(tree_min.to_bits()) << 32 | u128::from(tiles_min.to_bits());
    let split = SplitArea::pair(tr("Library"), Axis::X, (LibraryPane::Tree, LibraryPane::Tiles), SplitSize::FixedFirst(width), rules, revision)
        .divider_label(tr("Library divider"))
        .show(ui, |ui, body| {
            for (pane, rect) in body.group_frames::<LibraryPane>() {
                Stack::new().show_at(ui, rect, |ui, _| match pane {
                    // The tree's own toolbar heads it, with a rule under it
                    LibraryPane::Tree => {
                        tree_actions::toolbar(app, ui);
                        Divider::horizontal().show(ui);
                        let version = egui::Id::unique((
                            app.session.document_id,
                            app.session.revision(),
                            app.session.library_generation(),
                            &app.ui.library_category,
                            &app.ui.library_expanded,
                            app.ui.library_favorites.len(),
                            &app.ui.library_user,
                            &app.ui.library_tree_menu,
                            &app.ui.library_reveal,
                            &app.ui.prefs.language,
                        ))
                        .value();
                        let tree = CategoryTree { version, app, entries: all };
                        craft_ui::contract::MemoView::new("library-categories", tree, |tree, ui| category_tree(tree.app, ui, tree.entries)).show(ui);
                    }
                    // The search toolbar heads the tiles, beside the tree, not across the whole panel
                    LibraryPane::Tiles => {
                        search_row(app, ui, target);
                        Divider::horizontal().show(ui);
                        // The tiles sit in a sunken well under the rule, as the reference's
                        Stack::new().fill().surface(SurfaceKind::Sunken).show(ui, |ui, _| items(app, ui, all, target));
                    }
                });
            }
        });
    for event in split.output.pair_size() {
        if let Some(SplitSize::FixedFirst(first)) = event.value() {
            app.ui.library_tree_width = *first;
        }
    }
    if split.output.reset.is_some() {
        app.ui.library_tree_width = 0.0;
    }
}

/// The tree's default width, as the reference's tree stands beside its tiles.
const TREE_WIDTH: f32 = 185.0;

/// The least default width of the tree, so its names stay readable beside one column of tiles in a narrow panel.
const TREE_LEAST: f32 = 120.0;

/// The width the search field asks for, in characters: the reference's field stops near the middle of its toolbar
/// with the filter and favourite buttons right after it. A narrow pane narrows it before anything else.
const SEARCH_CHARS: u16 = 34;

/// The toolbar over the tiles, laid out as the reference's: the grip, the search field, then Filter by type and the
/// favourite star at the start, and the view menu and Toggle icon label at the end, with the room between them empty.
/// A pane too narrow for that line gives the field the first line and wraps the buttons under it, so every button
/// stays in reach.
fn search_row(app: &mut MaterialCraftApp, ui: &mut Ui, target: &LibraryTarget) {
    // The bar wraps rather than scrolls, so the buttons it moves under the field stay in view
    Bar::new(tr("Library tools"), BarKind::Tool).compact().wrap().show(ui, |ui, cx| {
        let line = cx.id.with("library-search-line");
        let one_line = craft_ui::layout::fits_one_line(ui, line, |ui| {
            Row::new().gap(Gap::Tight).show(ui, |ui, _| {
                search_start(app, ui, target, false);
                search_end(app, ui);
            });
        });
        if one_line {
            Row::new().fill_width().gap(Gap::Tight).align(RowAlign::SpaceBetween).show(ui, |ui, _| {
                Row::new().gap(Gap::Tight).show(ui, |ui, _| search_start(app, ui, target, false));
                Row::new().gap(Gap::Tight).show(ui, |ui, _| search_end(app, ui));
            });
        } else {
            search_start(app, ui, target, true);
            search_end(app, ui);
        }
    });
}

/// The start of the search toolbar: the grip, the search field at the reference's width, Filter and the favourite
/// star; with `fill`, the field takes the whole line and the grip is left out.
fn search_start(app: &mut MaterialCraftApp, ui: &mut Ui, target: &LibraryTarget, fill: bool) {
    // The grip marks the toolbar's start on its one line; over a wrapped toolbar it would take a line of its own
    if !fill {
        let _ = Icon::new(IconSpec::svg(IconId::new("grip")).ink(Ink::Muted)).show(ui);
    }
    let hint = match target.canvas {
        LibraryCanvas::Function => tr("Search functions"),
        LibraryCanvas::Pattern => tr("Search FX-Map nodes"),
        LibraryCanvas::Any | LibraryCanvas::Material => tr("Search"),
    };
    let field = TextField::search(tr("Search the library"), Bind::bound(&mut app.ui.library_search)).placeholder(hint);
    let _ = if fill { field.sizing(Sizing::FillWidth) } else { field.width_chars(SEARCH_CHARS) }.show(ui);
    filter_menu(app, ui);
    let selected = app.ui.library_selected.clone();
    let favorite = selected.as_ref().is_some_and(|id| app.ui.library_favorites.contains(id));
    let tooltip = if favorite { tr("Remove from favorites") } else { tr("Add to favorites") };
    let star = IconButton::new(IconId::new("star")).label(tooltip).tooltip(tooltip).enabled(selected.is_some()).selected(favorite).show(ui);
    if star.clicked()
        && let Some(id) = selected
    {
        toggle_favorite(app, &id);
    }
}

/// The end of the search toolbar: the view menu and Toggle icon label, which shows or hides the tiles' names.
fn search_end(app: &mut MaterialCraftApp, ui: &mut Ui) {
    view_menu(app, ui);
    let name = tr("Toggle icon label");
    let labels = app.ui.prefs.library_labels;
    if IconButton::new(IconId::new("captions")).label(name).tooltip(name).selected(labels).show(ui).clicked() {
        app.ui.prefs.library_labels = !labels;
    }
}

/// The views the view menu offers, in order: the label and what it sets (`None` for the list).
const VIEWS: [(&str, Option<LibraryIcons>); 5] = [
    ("Large Icons", Some(LibraryIcons::Large)),
    ("Medium Icons", Some(LibraryIcons::Medium)),
    ("Small Icons", Some(LibraryIcons::Small)),
    ("Tiny Icons", Some(LibraryIcons::Tiny)),
    ("List Icons", None),
];

/// The button that opens the menu of views: the four tile sizes and the list.
fn view_menu(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let name = tr("View modes");
    // The opener shows the view in use: a grid for the tiles, lines for the list
    let glyph = if app.ui.prefs.library_list { "list" } else { "grid" };
    let opener = IconButton::new(IconId::new(glyph)).label(name).tooltip(name).popup(PopupKind::Menu).popup_mark(PopupMark::Menu).show(ui);
    // Measuring the button must not clear the open menu's keyboard shortcuts and trigger another repaint
    if !craft_ui::runtime::measure::effect(ui.ctx(), "Library view menu") {
        return;
    }
    Menu::new(name).values().opened_by(&opener.response, Trigger::Press).show(ui, |ui, _| {
        for (label, icons) in VIEWS {
            let current = match icons {
                Some(icons) => !app.ui.prefs.library_list && app.ui.prefs.library_icons == icons,
                None => app.ui.prefs.library_list,
            };
            if MenuItem::new(tr(label)).radio_mark(current).show(ui).ran {
                app.ui.prefs.library_list = icons.is_none();
                if let Some(icons) = icons {
                    app.ui.prefs.library_icons = icons;
                }
            }
        }
        // MaterialCraft's own: read the library's packages again
        Divider::horizontal().show(ui);
        if MenuItem::new(tr("Reload library")).show(ui).ran {
            app.run("library.reload", serde_json::json!({}));
        }
    });
}

/// Filter by type: the graph types the entries are for, as the reference's menu, then MaterialCraft's own availability
/// and canvas filters. Checking a type shows its entries from the whole library, so it leaves the selected category.
/// A `ui.library.filter` request opens or closes the menu through its `open` binding; it is cleared once the menu
/// reports closed.
fn filter_menu(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let filtered = app.ui.library_types.any() || !app.ui.library_show_missing || !app.ui.library_show_other;
    let funnel = IconButton::new(IconId::new("funnel"))
        .label(tr("Filter"))
        .tooltip(tr("Filter by type..."))
        .selected(filtered)
        .popup(PopupKind::Menu)
        .popup_mark(PopupMark::Menu)
        .show(ui)
        .response;
    // Measuring the button must not bind or clear the filter request
    if !craft_ui::runtime::measure::effect(ui.ctx(), "Library filter menu") {
        return;
    }
    let request = app.hooks.library_filter;
    app.hooks.library_filter_shown = request.is_some();
    let mut want = request.unwrap_or(false);
    let menu = Menu::new(tr("Filter")).opened_by(&funnel, if request.is_some() { Trigger::Manual } else { Trigger::Press });
    let menu = if request.is_some() { menu.open(Bind::bound(&mut want)) } else { menu };
    let shown = menu.show(ui, |ui, _| {
        let checked = app.ui.library_types.checked();
        for (at, (label, checked)) in LibraryTypes::LABELS.into_iter().zip(checked).enumerate() {
            if MenuItem::new(tr(label)).check(checked).show(ui).ran {
                app.ui.library_types.flip(at);
                if !checked {
                    app.ui.library_category.clear();
                }
            }
        }
        Divider::horizontal().show(ui);
        let missing = app.ui.library_show_missing;
        if MenuItem::new(tr("Show nodes not in MaterialCraft yet")).check(missing).show(ui).ran {
            app.ui.library_show_missing = !missing;
        }
        let other = app.ui.library_show_other;
        if MenuItem::new(tr("Show nodes for other graph types")).check(other).show(ui).ran {
            app.ui.library_show_other = !other;
        }
    });
    if request == Some(false) || (request.is_some() && shown.output.closed.is_some()) {
        app.hooks.library_filter = None;
    }
}

/// Toggle an entry while bounding the saved favorites list.
fn toggle_favorite(app: &mut MaterialCraftApp, id: &str) {
    if let Some(index) = app.ui.library_favorites.iter().position(|favorite| favorite == id) {
        app.ui.library_favorites.remove(index);
    } else if app.ui.library_favorites.len() < 512 {
        app.ui.library_favorites.push(id.to_string());
    }
}

/// Persist the expansion state of one category.
fn set_open(app: &mut MaterialCraftApp, category: &str, open: bool) {
    if open {
        app.ui.library_expanded.insert(category.to_string());
    } else {
        app.ui.library_expanded.remove(category);
    }
}

/// How many entries a category holds, its sub-categories included
fn count(entries: &[LibraryEntry], category: &str) -> usize {
    entries.iter().filter(|entry| entry.category == category || entry.category.strip_prefix(category).is_some_and(|rest| rest.starts_with('/'))).count()
}

/// One row of the category tree.
struct CategoryRow {
    /// The category key the row selects.
    category: String,
    /// The translated name, or a user item's own name.
    label: String,
    /// 0 for a top category or a root folder, 1 for what sits under one.
    depth: usize,
    /// `Some(open)` for a row with rows under it.
    open: Option<bool>,
    /// The entries the category holds; `None` for a user folder or filter, which the tooltip does not count.
    count: Option<usize>,
}

/// The tree's rows in display order, keyed by category: Favorites, the known categories with the sub-categories and
/// user filters of the open ones, then the categories packages add in the order the entries first name them, then the
/// user's folders with their filters.
struct CategoryRows(Vec<CategoryRow>);

impl CategoryRows {
    /// The rows for `entries` under the app's expanded set.
    fn of(app: &MaterialCraftApp, entries: &[LibraryEntry]) -> Self {
        let row = |label: &str, category: &str, depth: usize, open: Option<bool>, count: usize| CategoryRow {
            category: category.to_string(),
            label: tr(label).to_string(),
            depth,
            open,
            count: Some(count),
        };
        let user = &app.ui.library_user;
        let users = |parent: &str, depth: usize, rows: &mut Vec<CategoryRow>| {
            for item in user.children(parent) {
                let key = LibraryUserItems::key(item.id);
                // A folder is a group even while empty, as the reference's
                let open = (!item.is_filter()).then(|| app.ui.library_expanded.contains(&key));
                rows.push(CategoryRow { category: key.clone(), label: item.name.clone(), depth, open, count: None });
                if open == Some(true) {
                    for child in user.children(&key) {
                        let child_key = LibraryUserItems::key(child.id);
                        rows.push(CategoryRow { category: child_key, label: child.name.clone(), depth: depth + 1, open: None, count: None });
                    }
                }
            }
        };
        let mut rows = vec![row("Favorites", FAVORITES, 0, None, app.ui.library_favorites.len())];
        for (top, subs) in CATEGORIES {
            let groups = !subs.is_empty() || user.children(top).next().is_some();
            let open = groups.then(|| app.ui.library_expanded.contains(*top));
            rows.push(row(top, top, 0, open, count(entries, top)));
            if open == Some(true) {
                for sub in *subs {
                    let category = format!("{top}/{sub}");
                    rows.push(row(sub, &category, 1, None, count(entries, &category)));
                }
                users(top, 1, &mut rows);
            }
        }
        let mut extra: Vec<&str> = Vec::new();
        for entry in entries {
            let top = entry.category.split('/').next().unwrap_or("");
            if !top.is_empty() && !CATEGORIES.iter().any(|(name, _)| *name == top) && !extra.contains(&top) {
                extra.push(top);
            }
        }
        rows.extend(extra.into_iter().map(|top| row(top, top, 0, None, count(entries, top))));
        users("", 0, &mut rows);
        CategoryRows(rows)
    }

    /// The row of `key`.
    fn get(&self, key: &str) -> Option<&CategoryRow> {
        self.0.iter().find(|row| row.category == key)
    }
}

impl DisplayOrder<String> for CategoryRows {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> String {
        self.0[at].category.clone()
    }

    fn index_of(&self, key: &String) -> Option<usize> {
        self.0.iter().position(|row| &row.category == key)
    }

    fn depth(&self, at: usize) -> usize {
        self.0[at].depth
    }

    fn has_children(&self, at: usize) -> bool {
        self.0[at].open.is_some()
    }

    fn open(&self, at: usize) -> bool {
        self.0[at].open == Some(true)
    }
}

impl ItemSource<String> for CategoryRows {}

/// Draw known categories first, followed by categories supplied by packages.
#[derive(craft_ui::contract::MemoProps)]
struct CategoryTree<'a> {
    version: u64,
    #[memo_props(covered_by = "version", reason = "the tree reads the selected category, open rows and favorite count")]
    app: &'a mut MaterialCraftApp,
    #[memo_props(covered_by = "version", reason = "the library generation and the active package version cover the resolved entries")]
    entries: &'a [LibraryEntry],
}

fn category_tree(app: &mut MaterialCraftApp, ui: &mut Ui, entries: &[LibraryEntry]) {
    let rows = CategoryRows::of(app, entries);
    let selection = rows.index_of(&app.ui.library_category).map_or_else(Selection::default, |_| Selection::single(app.ui.library_category.clone()));
    let list = List::<String>::new(tr("Library categories"))
        .id(tree_actions::list_id())
        .tree(true)
        .select(SelectMode::Single)
        .selection(Bind::given(selection))
        .rename(true)
        .can_rename(|key| LibraryUserItems::is_user(key))
        .deletable(true);
    // A folder or filter just added comes into view, at the end of a long tree
    let list = match app.ui.library_reveal.take() {
        Some((key, 0)) => list.reveal(key),
        Some((key, passes)) => {
            app.ui.library_reveal = Some((key, passes - 1));
            ui.ctx().request_repaint();
            list
        }
        None => list,
    };
    let out = list.show_items(ui, &rows, &mut |category, _| {
        let Some(row) = rows.get(category) else { return ListRow::new("") };
        let name = &row.label;
        let item = ListRow::new(name.clone()).icon(IconSpec::svg(tree_icon(app, &row.category))).depth(row.depth);
        let item = match row.count {
            Some(count) => item.tooltip(trf("{name}: {count} entries", &[("name", name), ("count", &count)])),
            None => item,
        };
        // A row that opens reads in bold, as the reference's; its sub-categories and filters do not
        match row.open {
            Some(open) => item.group(open).strong(true),
            None => item,
        }
    });
    for event in out.events {
        match event {
            // A click on a closed group selects it and opens it
            CollectionEvent::Selection { change: SelectionChange::Set(keys), by, .. } => {
                if let Some(category) = keys.last() {
                    app.ui.library_category = category.clone();
                    let closed_group = rows.0.iter().any(|row| &row.category == category && row.open == Some(false));
                    if matches!(by, LeadSource::Pointer) && closed_group {
                        set_open(app, category, true);
                    }
                }
            }
            // A click on the selected group toggles it
            CollectionEvent::Picked { key, .. } => {
                if let Some(open) = rows.0.iter().find(|row| row.category == key).and_then(|row| row.open) {
                    set_open(app, &key, !open);
                }
            }
            CollectionEvent::Open(change) => set_open(app, &change.key, change.open),
            CollectionEvent::ContextMenu(request) => {
                app.ui.library_tree_menu = Some(request.key.clone());
                app.ui.library_category = request.key;
            }
            CollectionEvent::Rename(EditEvent::Commit { after, .. }) => {
                app.ui.library_user.rename(&after.key, &after.name);
            }
            // Del removes the selected folder or filter, as the reference's; the built-in rows stay
            CollectionEvent::Delete(keys) => {
                let order: Vec<String> = rows.0.iter().map(|row| row.category.clone()).collect();
                for key in keys.into_iter().filter(|key| LibraryUserItems::is_user(key)) {
                    tree_actions::remove(app, &key, &order);
                }
            }
            _ => {}
        }
    }

    // Menu::context needs the request on every pass while the menu is open
    if let Some(request) = &out.menu {
        let order: Vec<String> = rows.0.iter().map(|row| row.category.clone()).collect();
        tree_actions::context_menu(app, ui, &out.response, &request.key, &order);
    }
}

/// The last filtered display order. Holding only a weak catalog identity lets replaced packages be released.
pub(crate) struct LibraryRows {
    catalog: std::sync::Weak<Vec<LibraryEntry>>,
    language: craft_i18n::Lang,
    search: String,
    category: String,
    favorites: Vec<String>,
    canvas: Option<LibraryCanvas>,
    show_missing: bool,
    types: LibraryTypes,
    rules: Option<Vec<FilterRule>>,
    descending: bool,
    order: Vec<usize>,
    at: HashMap<String, usize>,
}

fn visible(app: &mut MaterialCraftApp, entries: &Arc<Vec<LibraryEntry>>, target: &LibraryTarget) -> Arc<LibraryRows> {
    let language = crate::i18n::lang();
    let search = app.ui.library_search.trim();
    let category = if search.is_empty() { app.ui.library_category.as_str() } else { "" };
    // A user filter keeps what passes its rules from the whole library; a user folder shows nothing of its own
    let rules = app.ui.library_user.rules(category).map(<[FilterRule]>::to_vec);
    let favorites: &[String] = if category == FAVORITES || rules.is_some() { &app.ui.library_favorites } else { &[] };
    let canvas = (!app.ui.library_show_other).then_some(target.canvas);
    let show_missing = app.ui.library_show_missing;
    let types = app.ui.library_types;
    let descending = app.ui.prefs.library_list && app.ui.library_descending;
    if let Some(rows) = &app.library_rows
        && rows.catalog.as_ptr() == Arc::as_ptr(entries)
        && rows.language == language
        && rows.search == search
        && rows.category == category
        && rows.favorites == favorites
        && rows.canvas == canvas
        && rows.show_missing == show_missing
        && rows.types == types
        && rows.rules == rules
        && rows.descending == descending
    {
        return Arc::clone(rows);
    }

    let translations = crate::i18n::host_i18n();
    let query = search.to_lowercase();
    let mut order: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            if (!show_missing && entry.missing.is_some()) || canvas.is_some_and(|canvas| entry.canvas != LibraryCanvas::Any && entry.canvas != canvas) {
                return false;
            }
            if !types.keeps(entry.canvas) {
                return false;
            }
            if !query.is_empty() {
                return translations.t(language, &entry.label).to_lowercase().contains(&query) || entry.id.to_lowercase().contains(&query);
            }
            if let Some(rules) = &rules {
                let favorite = favorites.contains(&entry.id);
                return rules.iter().all(|rule| rule.passes(entry, favorite));
            }
            match category {
                "" => true,
                FAVORITES => favorites.contains(&entry.id),
                category if LibraryUserItems::is_user(category) => false,
                category => entry.category == category || entry.category.strip_prefix(category).is_some_and(|rest| rest.starts_with('/')),
            }
        })
        .map(|(index, _)| index)
        .collect();
    order.sort_by_cached_key(|&index| (translations.t(language, &entries[index].label).to_lowercase(), entries[index].id.as_str()));
    if descending {
        order.reverse();
    }
    let at = order.iter().enumerate().map(|(row, &index)| (entries[index].id.clone(), row)).collect();
    let rows = Arc::new(LibraryRows {
        catalog: Arc::downgrade(entries),
        language,
        search: search.into(),
        category: category.into(),
        favorites: favorites.to_vec(),
        canvas,
        show_missing,
        types,
        rules,
        descending,
        order,
        at,
    });
    app.library_rows = Some(Arc::clone(&rows));
    rows
}

/// The visible entries as the display order of a collection, keyed by entry id.
struct EntryRows<'a> {
    entries: &'a [LibraryEntry],
    rows: &'a LibraryRows,
}

impl<'a> EntryRows<'a> {
    /// The entry with id `id`.
    fn get(&self, id: &str) -> Option<&'a LibraryEntry> {
        self.rows.at.get(id).map(|at| &self.entries[self.rows.order[*at]])
    }
}

impl DisplayOrder<String> for EntryRows<'_> {
    fn len(&self) -> usize {
        self.rows.order.len()
    }

    fn key(&self, at: usize) -> String {
        self.entries[self.rows.order[at]].id.clone()
    }

    fn index_of(&self, key: &String) -> Option<usize> {
        self.rows.at.get(key).copied()
    }
}

impl ItemSource<String> for EntryRows<'_> {}

/// What dragging `entry` from the library carries for the library canvases, when the open graph takes it.
fn library_payload(target: &LibraryTarget, entry: &LibraryEntry) -> Option<LibraryDrag> {
    match &entry.item {
        LibraryItem::Operation { .. } | LibraryItem::FunctionInstance { .. } | LibraryItem::Pattern { .. } => None,
        _ => target.takes(entry).then(|| LibraryDrag(entry.id.clone())),
    }
}

/// What dragging `entry` carries for the Function canvas, when the open graph takes it.
fn function_payload(target: &LibraryTarget, entry: &LibraryEntry) -> Option<FunctionLibraryDrag> {
    if !target.takes(entry) {
        return None;
    }
    match &entry.item {
        LibraryItem::Operation { operation } => Some(FunctionLibraryDrag::Operation(operation.clone())),
        LibraryItem::FunctionInstance { package, graph } => Some(FunctionLibraryDrag::Instance { package: package.clone(), graph: graph.clone() }),
        _ => None,
    }
}

/// The picture of an entry: its cooked thumbnail through the library's store.
struct Pictures<'a> {
    thumbs: &'a Thumbs,
    ctx: egui::Context,
    source: crate::thumbs::LibrarySource,
    request: ThumbRequest,
}

/// Paints one entry's thumbnail in the rect it is given.
type ThumbPainter = Box<dyn FnOnce(&ContentPainterCx, Rect)>;

impl Pictures<'_> {
    /// The painter of `entry`'s thumbnail when it has one to show now (the cooked picture, or an older one standing in).
    /// Only the entries the collection asks for are cooked, which are the ones in view.
    fn of(&self, entry: &LibraryEntry) -> Option<ThumbPainter> {
        let key = match &entry.item {
            LibraryItem::Node { def } if entry.missing.is_none() && def != "dot" => LibraryThumb::Node(def.clone()),
            LibraryItem::Instance { package, graph } if entry.missing.is_none() => LibraryThumb::Graph { package: package.clone(), graph: graph.clone() },
            _ => return None,
        };
        let store = self.thumbs.library_thumbs(&self.ctx);
        let state: TextureState = store.state(&self.ctx, &self.source, &key, &self.request, Priority::VISIBLE);
        state.shown()?;
        Some(Box::new(move |cx, rect| {
            store.paint(cx, rect, &state, &ThumbPaint::default());
        }))
    }
}

/// The tooltip of an entry: its name, category and description, then why the open graph can't take it.
fn entry_tooltip(target: &LibraryTarget, entry: &LibraryEntry) -> String {
    let mut tip = format!("{}\n{}", entry.label, tr(&entry.category));
    if !entry.description.is_empty() {
        tip.push_str(&format!("\n\n{}", entry.description));
    }
    if let Some(reason) = target.refusal(entry).or_else(|| entry.warning.clone()) {
        tip.push_str(&format!("\n\n{reason}"));
    }
    tip
}

/// Apply the events of the entries collection: selection, and the entry a double click adds.
fn entry_events<E>(app: &mut MaterialCraftApp, events: Vec<CollectionEvent<String, E>>, rows: &EntryRows<'_>, target: &LibraryTarget) -> Option<LibraryEntry> {
    let mut add = None;
    for event in events {
        match event {
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                if let Some(id) = keys.last() {
                    app.ui.library_selected = Some(id.clone());
                }
            }
            CollectionEvent::ContextMenu(request) => app.ui.library_selected = Some(request.key),
            CollectionEvent::Activate(id) => add = rows.get(&id).filter(|entry| target.takes(entry)).map(|entry| (*entry).clone()),
            _ => {}
        }
    }
    add
}

/// The context menu of the entry the collection's request names: add it to the graph, or change its star. Both run after the pass.
fn entry_menu(
    app: &MaterialCraftApp,
    ui: &mut Ui,
    opener: &Response,
    key: Option<&str>,
    rows: &EntryRows<'_>,
    target: &LibraryTarget,
) -> (Option<LibraryEntry>, Option<String>) {
    let Some(entry) = key.and_then(|id| rows.get(id)) else { return (None, None) };
    let takes = target.takes(entry);
    let label = if app.ui.library_favorites.contains(&entry.id) { tr("Remove From Favorites") } else { tr("Add To Favorites") };
    let (mut add, mut favorite) = (None, None);

    let _ = Menu::context(tr("Library entry"), opener).show(ui, |ui, _| {
        if MenuItem::new(tr("Add to graph")).enabled(takes).show(ui).ran {
            add = Some(entry.clone());
        }
        if MenuItem::new(label).icon(IconSpec::svg(IconId::new("star"))).show(ui).ran {
            favorite = Some(entry.id.clone());
        }
        // What the entry is, as the reference lists under the favourite row
        Divider::horizontal().show(ui);
        let extension = RuleField::Extension.of(entry);
        let facts = [("Name", entry.label.as_str()), ("Url", entry.id.as_str()), ("Category", entry.category.as_str()), ("Extension", extension)];
        for (field, value) in facts.into_iter().filter(|(_, value)| !value.is_empty()) {
            let _ = MenuItem::new(tr(field)).detail(value.to_string()).enabled(false).show(ui);
        }
    });
    (add, favorite)
}

/// Draw matching entries and dispatch compatible additions or favorite changes.
fn items(app: &mut MaterialCraftApp, ui: &mut Ui, entries: &Arc<Vec<LibraryEntry>>, target: &Arc<LibraryTarget>) {
    let order = visible(app, entries, target);
    let rows = EntryRows { entries, rows: &order };
    let empty = match app.ui.library_category.as_str() {
        FAVORITES if app.ui.library_search.trim().is_empty() => tr("Select an entry and click the star to add it to Favorites"),
        // A folder shows nothing of its own, as the reference's: its filters do
        category if app.ui.library_search.trim().is_empty() && app.ui.library_user.get(category).is_some_and(|item| !item.is_filter()) => {
            tr("Add a filter to this folder to show entries here")
        }
        category if app.ui.library_search.trim().is_empty() && !category.is_empty() => tr("Nothing in this category yet"),
        _ => tr("Nothing matches"),
    };
    let (icons, labels) = (app.ui.prefs.library_icons, app.ui.prefs.library_labels);
    let size = picture_size(icons, labels);
    let ctx = ui.ctx().clone();
    let env = Env::of(ui);
    let cx = StyleCx::of_env(&ctx, &env);
    let (nodes, categories) = (cx.token_group::<NodeColors>(), cx.token_group::<CategoryColors>());
    // A cell's picture is as tall as the cell; the list's as tall as its row
    let picture_side = if app.ui.prefs.library_list { LIST_ROW } else { size.y };
    let request = ThumbRequest::for_cell(picture_side, ctx.pixels_per_point());
    let pictures = Pictures { thumbs: &app.thumbs, ctx: ctx.clone(), source: app.thumbs.library_source(&app.session.library), request };
    let selection =
        app.ui.library_selected.as_ref().filter(|id| rows.index_of(id).is_some()).map_or_else(Selection::default, |id| Selection::single(id.clone()));
    let hue = |entry: &LibraryEntry| match &entry.item {
        LibraryItem::Node { def } if entry.missing.is_none() => nodes.header(def),
        _ => categories.of(&entry.category),
    };
    let (for_canvas, for_function) = (entries.clone(), entries.clone());
    let (canvas_target, function_target) = (target.clone(), target.clone());
    let library_drag =
        move |drag: &ListDrag<String>| for_canvas.iter().find(|entry| entry.id == drag.grabbed).and_then(|entry| library_payload(&canvas_target, entry));
    let function_drag =
        move |drag: &ListDrag<String>| for_function.iter().find(|entry| entry.id == drag.grabbed).and_then(|entry| function_payload(&function_target, entry));
    let favorites = &app.ui.library_favorites;

    let (add, favorite, sorted) = if app.ui.prefs.library_list {
        // The reference's list: Name, Date modified and Url, sorted by name
        let columns = vec![
            ColumnSpec::new(NAME_COLUMN, tr("Name"), ColumnWidth::fill(1.0)).sortable().resizable(),
            ColumnSpec::new(DATE_COLUMN, tr("Date modified"), ColumnWidth::fill(1.0)).resizable(),
            ColumnSpec::new(URL_COLUMN, tr("Url"), ColumnWidth::fill(1.0)).resizable(),
        ];
        let out = List::<String>::new(tr("Library entries"))
            .columns(columns)
            .sort(ColumnSort::new(NAME_COLUMN, app.ui.library_descending))
            .select(SelectMode::Single)
            .selection(Bind::given(selection))
            .activate(ActivateOn::DoubleClick)
            .empty(empty)
            .drag_payload(library_drag)
            .drag_payload(function_drag)
            .show_items(ui, &rows, &mut |id, _| {
                let Some(entry) = rows.get(id) else { return ListRow::new("") };
                let url = match &entry.item {
                    LibraryItem::Instance { .. } | LibraryItem::FunctionInstance { .. } => entry.id.clone(),
                    _ => String::new(),
                };
                let mut row = ListRow::new(entry.label.clone())
                    .tooltip(entry_tooltip(target, entry))
                    .stripe(DataColor::new(rgba_color(hue(entry))), StrokeWidth::Medium)
                    .cell(DATE_COLUMN, String::new())
                    .cell(URL_COLUMN, url);
                row = match pictures.of(entry) {
                    Some(paint) => row.thumb(ThumbSize::Custom(ThumbPoints::new(LIST_ROW as u16)), paint),
                    None => row.icon(IconSpec::svg(entry_icon(entry))),
                };
                if !target.takes(entry) {
                    row = row.ink(RowInk::Muted);
                }
                // A favourite shows its star at the row's end, as in tile view; a warning takes the place
                if favorites.contains(&entry.id) {
                    row = row.trailing_icon(IconId::new("star"), tr("Favorite"));
                }
                if let Some(warning) = &entry.warning {
                    row = row.trailing_icon(IconId::new("warning"), warning.clone()).trailing_tone(Tone::Warn);
                }
                row
            });
        let menu_key = out.menu.as_ref().map(|request| request.key.clone());
        let sorted = out.events.iter().find_map(|event| match event {
            CollectionEvent::Column(ColumnEvent::Sort { descending, .. }) => Some(*descending),
            _ => None,
        });
        let picked = entry_events(app, out.events, &rows, target);
        let (add, favorite) = entry_menu(app, ui, &out.response, menu_key.as_deref(), &rows, target);
        (picked.or(add), favorite, sorted)
    } else {
        let beside = labels && names_beside(icons);
        let lines = if icons == LibraryIcons::Small { 2 } else { 1 };
        let out = tile_grid(icons, labels)
            .select(SelectMode::Single)
            .selection(Bind::given(selection))
            .empty(empty)
            .drag_payload(library_drag)
            .drag_payload(function_drag)
            .show_items(ui, &rows, &mut |id, _| {
                let Some(entry) = rows.get(id) else { return Tile::new("") };
                let tint = DataColor::new(rgba_color(hue(entry)));
                let mut tile = Tile::new(entry.label.clone()).tooltip(entry_tooltip(target, entry)).hue(tint);
                tile = if beside {
                    // Small and Tiny paint the name beside the picture, in one cell the grid lays out in columns
                    let face = row_tile::RowFace { name: entry.label.clone(), lines, hue: tint, icon: entry_icon(entry) };
                    let picture = pictures.of(entry);
                    tile.plateless().thumb(ThumbAspect::of_size(size.x, size.y), move |cx, rect| row_tile::paint(cx, rect, &face, picture))
                } else {
                    match pictures.of(entry) {
                        Some(paint) => tile.thumb(ThumbAspect::SQUARE, paint),
                        None => tile.icon(entry_icon(entry)),
                    }
                };
                if !target.takes(entry) {
                    tile = tile.dimmed();
                }
                // A favourite's star sits in the picture's top end corner, as in 0.4.1
                if favorites.contains(&entry.id) {
                    tile = tile.badge(TileBadge::new(BadgeSlot::EndTop, BadgeKind::Glyph(IconId::new("star")), Tone::Neutral, Some(tr("Favorite").into())));
                }
                if entry.missing.is_some() {
                    tile = tile.badge(TileBadge::new(
                        BadgeSlot::EndTop,
                        BadgeKind::Glyph(IconId::new("clock")),
                        Tone::Neutral,
                        Some(tr("Not in MaterialCraft yet").into()),
                    ));
                }
                match &entry.warning {
                    Some(warning) => tile.status(TileStatus::Offline(Some(warning.clone().into()))),
                    None => tile,
                }
            });
        let opener = out.response.response.clone();
        let menu_key = out.response.menu.as_ref().map(|request| request.key.clone());
        let picked = entry_events(app, out.response.events, &rows, target);
        let (add, favorite) = entry_menu(app, ui, &opener, menu_key.as_deref(), &rows, target);
        (picked.or(add), favorite, None)
    };
    if let Some(descending) = sorted {
        app.ui.library_descending = descending;
    }
    if let Some(id) = favorite {
        toggle_favorite(app, &id);
    }
    if let Some(entry) = add {
        add_entry(app, &entry);
    }
}

/// The height of a row of the list view, as the reference's.
const LIST_ROW: f32 = 26.0;

/// The list view's columns.
const NAME_COLUMN: ColumnKey = ColumnKey::new("name");
const DATE_COLUMN: ColumnKey = ColumnKey::new("modified");
const URL_COLUMN: ColumnKey = ColumnKey::new("url");

/// Add `entry` to the open graph: native nodes next to the selection, the rest in the view
pub(crate) fn add_entry(app: &mut MaterialCraftApp, entry: &LibraryEntry) {
    if entry.canvas == LibraryCanvas::Any {
        let target = crate::annotation::target(app);
        crate::annotation::activate(app, target);
        let camera = crate::annotation::camera(app);
        let at = [camera.center.x as f32, camera.center.y as f32];
        if let Some(result) = app.run("library.add", serde_json::json!({"entry": entry.id, "at": at, "snapToGrid": app.ui.prefs.snap_to_grid})) {
            let id = result["result"]["id"].as_u64().and_then(|id| u32::try_from(id).ok());
            let selection = if app.session.annotation_selection.is_some() { Vec::new() } else { id.into_iter().collect() };
            if let Some(editor) = &mut app.function_editor {
                editor.selection = selection.clone();
                editor.selected_wires = craft_behavior::Selection::default();
            }
            if let Some(editor) = &mut app.pattern_editor {
                editor.selection = selection;
                editor.selected_wires = craft_behavior::Selection::default();
            }
        }
        return;
    }

    match &entry.item {
        LibraryItem::Operation { operation } => crate::function::library::add(app, &FunctionLibraryDrag::Operation(operation.clone())),
        LibraryItem::FunctionInstance { package, graph } => {
            crate::function::library::add(app, &FunctionLibraryDrag::Instance { package: package.clone(), graph: graph.clone() })
        }
        LibraryItem::Pattern { kind } => crate::pattern::library::add(app, *kind),
        LibraryItem::Node { def } => crate::graph::add_node_near_selection(app, def),
        _ => crate::graph::add_entry_in_view(app, &entry.id),
    }
}

#[cfg(test)]
#[path = "library.test.rs"]
mod tests;
