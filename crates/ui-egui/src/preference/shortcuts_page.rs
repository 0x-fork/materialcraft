//! Preferences ▸ Shortcuts. App and node bindings stay in the draft until Apply.

use std::borrow::Cow;

use craft_behavior::{ColumnWidth, IconId, SelectionChange, keyed};
use craft_keymap::{AssignError, Binding, Chord, CommandRef, Key, Overrides, Platform, Policy};
use craft_menu::shortcuts::ChordRecorder;
use craft_ui::buttons::IconButton;
use craft_ui::choice::Checkbox;
use craft_ui::contract::{Bind, CollectionEvent, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing};
use craft_ui::display::{Divider, Elide, Icon, Picture, Shade, Text};
use craft_ui::layout_components::{Grid, Row};
use craft_ui::list::ThumbAspect;
use craft_ui::patterns::preferences::{PageSpec, RowKind, RowSpec};
use craft_ui::primitives::{IconSpec, Priority, ThumbPaint, ThumbRequest, Thumbnails};
use craft_ui::style::TypeRole;
use craft_ui::tabs::{Tab, TabKind, TabStrip};
use craft_ui::text::TextField;
use egui::Ui;
use materialcraft_engine::node_library::LibraryItem;

use super::preferences_page::{SHORTCUTS, SHORTCUTS_TITLE};
use crate::MaterialCraftApp;
use crate::commands::{EXPLORER_SCOPE, GRAPH_SCOPE, VIEW2D_SCOPE, VIEW3D_SCOPE};
use crate::i18n::{tr, trf};
use crate::node_shortcuts::{NODE_ADD, bindable};
use crate::thumbs::{LibrarySource, LibraryThumb};

const NODES: &str = "shortcuts.nodes";
/// The side of a row's node picture, in points
const ICON_SIDE: f32 = 22.0;
// The icon catalog has no flow-arrow glyph, so spline stands in for entries without a node picture.
/// What a row shows where it has no node picture.
const FLOW_GLYPH: &str = "spline";
/// The clear-all button's icon.
const CLEAR_GLYPH: &str = "rotate_ccw";

/// The command that adds library entry `entry`.
fn command(entry: &str) -> CommandRef {
    CommandRef::new(format!("{NODE_ADD}{entry}"))
}

/// An empty override unbinds the command. A missing one inherits every default.
fn assigned(overrides: &Overrides, key: &str, defaults: &[Binding], platform: Platform) -> String {
    match overrides.get(key) {
        Some(texts) => texts.iter().filter_map(|text| Binding::parse(text).ok()).map(|b| b.trigger.display(platform)).collect::<Vec<_>>(),
        None => defaults.iter().map(|b| b.trigger.display(platform)).collect(),
    }
    .join(", ")
}

pub(super) fn page() -> PageSpec<'static> {
    PageSpec::new(
        SHORTCUTS,
        tr(SHORTCUTS_TITLE),
        vec![RowSpec::new(NODES, tr("Shortcuts"), RowKind::CustomRows).keywords("shortcut keys commands node creation search")],
    )
}

/// Removes every node creation shortcut from `overrides`; returns whether there was any.
fn clear_nodes(overrides: &mut Overrides) -> bool {
    let keys: Vec<String> = overrides.iter().filter(|(key, _)| key.starts_with(NODE_ADD)).map(|(key, _)| key.to_owned()).collect();
    for key in &keys {
        overrides.remove(key);
    }
    !keys.is_empty()
}

pub(super) fn reset(overrides: &mut Overrides) {
    *overrides = Overrides::new();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum ShortcutTab {
    #[default]
    Application,
    Nodes,
    Reference,
}

impl ShortcutTab {
    const ALL: [Self; 3] = [Self::Application, Self::Nodes, Self::Reference];

    fn label(self) -> &'static str {
        match self {
            Self::Application => "Application shortcuts",
            Self::Nodes => "Node creation shortcuts",
            Self::Reference => "Reference",
        }
    }
}

fn tabs(ui: &mut Ui, state: &mut super::preferences_state::State) {
    let source = keyed(&ShortcutTab::ALL[..], |tab: &ShortcutTab| *tab).with_text(|tab| Cow::Borrowed(tr(tab.label())));
    let out =
        TabStrip::new(tr("Shortcut categories"))
            .kind(TabKind::Text)
            .shown(state.shortcut_tab)
            .natural_height(true)
            .show_items(ui, &source, &mut |tab, _| Tab::new(tr(tab.label())));
    for event in out.response.events {
        if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
            && let Some(&chosen) = keys.last()
            && chosen != state.shortcut_tab
        {
            state.shortcut_tab = chosen;
            state.capturing = None;
            state.shortcut_search.clear();
            state.shortcut_key_search.clear();
            state.only_assigned = false;
        }
    }
}

/// Keep the shortcut fields aligned even when a row has a thumbnail or a reset button.
const EDIT_COLUMNS: [ColumnWidth; 4] = [ColumnWidth::fill(3.0), ColumnWidth::fill(1.6), ColumnWidth::fill(1.55), ColumnWidth::fill(0.55)];
const REFERENCE_COLUMNS: [ColumnWidth; 3] = [ColumnWidth::fill(2.2), ColumnWidth::fill(1.0), ColumnWidth::fill(2.2)];

fn header(ui: &mut Ui, tab: ShortcutTab) {
    let columns = if tab == ShortcutTab::Reference { &REFERENCE_COLUMNS[..] } else { &EDIT_COLUMNS[..] };
    Grid::new(columns).fill_width().show(ui, |ui, _| {
        for name in [if tab == ShortcutTab::Nodes { "NODES" } else { "ACTIONS" }, "CATEGORY", "SHORTCUT"] {
            let _ = Text::new(tr(name)).role(TypeRole::BodyStrong).show(ui);
        }
    });
    let _ = Divider::horizontal().show(ui);
}

fn category(def: &craft_keymap::CommandDef) -> &'static str {
    for (scope, name) in [(GRAPH_SCOPE, "Graph"), (VIEW2D_SCOPE, "2D View"), (VIEW3D_SCOPE, "3D View"), (EXPLORER_SCOPE, "Explorer")] {
        if scope.name() == def.scope.as_str() {
            return name;
        }
    }
    if def.command.id == "window.quit" {
        return "File";
    }
    crate::shortcuts_list::action_menu(&def.command.id).unwrap_or("Application")
}

fn filters(ui: &mut Ui, state: &mut super::preferences_state::State) -> bool {
    let mut clear = false;
    let tab = state.shortcut_tab;
    const COLUMNS: [ColumnWidth; 4] = [ColumnWidth::fill(2.0), ColumnWidth::fill(1.0), ColumnWidth::Content, ColumnWidth::Content];
    let count = match tab {
        ShortcutTab::Application => 3,
        ShortcutTab::Nodes => 4,
        ShortcutTab::Reference => 2,
    };
    Grid::new(&COLUMNS[..count]).fill_width().show(ui, |ui, _| {
        let placeholder = if tab == ShortcutTab::Nodes { "Search nodes or categories" } else { "Search actions or categories" };
        let _ = TextField::search(tr("Search"), Bind::bound(&mut state.shortcut_search)).placeholder(tr(placeholder)).sizing(Sizing::FillWidth).show(ui);
        let _ = TextField::search(tr("Search by shortcut"), Bind::bound(&mut state.shortcut_key_search))
            .placeholder(tr("Search by shortcut"))
            .sizing(Sizing::FillWidth)
            .show(ui);
        if tab != ShortcutTab::Reference {
            let _ = Checkbox::new(Bind::bound(&mut state.only_assigned)).label(tr("Assigned only")).show(ui);
        }
        if tab == ShortcutTab::Nodes {
            let any = state.draft.as_ref().is_some_and(|draft| draft.overrides.iter().any(|(key, texts)| key.starts_with(NODE_ADD) && !texts.is_empty()));
            clear = IconButton::new(IconId::new(CLEAR_GLYPH)).label(tr("Remove every node creation shortcut")).enabled(any).show(ui).clicked();
        }
    });
    let help = match tab {
        ShortcutTab::Application => "Select the pencil to change a shortcut. Press Backspace to clear it or Esc to cancel.",
        ShortcutTab::Nodes => "Press a shortcut over the material graph to add the node at the pointer.",
        ShortcutTab::Reference => "These controls are fixed. Unavailable actions are listed at the end.",
    };
    let _ = Text::new(tr(help)).shade(Shade::Muted).show(ui);
    clear
}

/// Return whether the user changed the draft. Only node creation needs the library and thumbnails.
pub(super) fn rows(app: &mut MaterialCraftApp, ui: &mut Ui) -> bool {
    let ctx = ui.ctx().clone();
    let platform = craft_ui::runtime::windows::os_of(&ctx);
    tabs(ui, &mut app.ui.preferences);
    let tab = app.ui.preferences.shortcut_tab;
    let catalog = (tab == ShortcutTab::Nodes).then(|| crate::library::entries(app));
    let state = &mut app.ui.preferences;
    let clear = filters(ui, state);
    let Some(overrides) = state.draft.as_ref().map(|draft| &draft.overrides) else { return false };
    let (search, key_search) = (state.shortcut_search.to_lowercase(), state.shortcut_key_search.to_lowercase());
    let matches = |label: &str, category: &str| search.is_empty() || label.to_lowercase().contains(&search) || category.to_lowercase().contains(&search);
    let keys_match = |keys: &str| key_search.is_empty() || keys.to_lowercase().contains(&key_search);
    header(ui, tab);
    let mut found = false;
    let mut started = None;
    let mut pressed = None;
    let mut row = |ui: &mut Ui, command: &CommandRef, label: &str, category: &str, defaults: &[Binding], icon: &mut dyn FnMut(&mut Ui)| {
        if !matches(label, category) && !command.id.to_lowercase().contains(&search) {
            return;
        }
        let key = command.key_text();
        let shortcut = assigned(overrides, &key, defaults, platform);
        if state.only_assigned && shortcut.is_empty() || !keys_match(&shortcut) {
            return;
        }
        found = true;
        let recording = state.capturing.as_deref() == Some(key.as_ref());
        Grid::new(&EDIT_COLUMNS).fill_width().id_salt(key.as_ref()).show(ui, |ui, _| {
            Row::new().show(ui, |ui, _| {
                icon(ui);
                let _ = Text::new(label.to_owned()).elide(Elide::End).show(ui);
            });
            let _ = Text::new(category.to_owned()).elide(Elide::End).shade(Shade::Muted).show(ui);
            let edit = trf("Shortcut for {label}", &[("label", &label)]);
            if recording {
                let out = ChordRecorder::new(edit.clone(), true, tr("Press keys…")).sizing(Sizing::FillWidth).show(ui);
                if let Some(chord) = out.chords.first() {
                    pressed = Some((command.clone(), Some(*chord)));
                }
            } else if shortcut.is_empty() {
                let _ = Text::new("—").shade(Shade::Muted).tooltip(tr("Unassigned")).show(ui);
            } else {
                let _ = Text::new(shortcut.clone()).show(ui);
            }
            Row::new().show(ui, |ui, _| {
                if IconButton::new(IconId::new("pencil")).label(edit.clone()).tooltip(edit.clone()).show(ui).clicked() {
                    started = Some(key.to_string());
                }
                if overrides.get(&key).is_some() {
                    let reset = trf("Reset shortcut for {label}", &[("label", &label)]);
                    if IconButton::new(IconId::new(CLEAR_GLYPH)).label(reset.clone()).tooltip(reset).show(ui).clicked() {
                        pressed = Some((command.clone(), None));
                    }
                }
            });
        });
    };

    if tab == ShortcutTab::Application {
        let map = craft_ui::runtime::commands::keymap(&ctx);
        let quit = map.as_ref().and_then(|map| map.bindable(&CommandRef::new("window.quit")));
        for def in app.catalog.defs().iter().chain(quit).filter(|def| crate::shortcuts_list::application_action(def)) {
            let label = match def.command.id.as_str() {
                "ui.newGraph" => "New graph",
                "ui.newFunctionGraph" => "New function graph",
                "file.newPackage" => "New empty package",
                _ => &def.label,
            };
            row(ui, &def.command, tr(label), tr(category(def)), &def.defaults, &mut |_| {});
        }
    } else if let Some(catalog) = catalog {
        let store = app.thumbs.library_thumbs(&ctx);
        let source = app.thumbs.library_source(&app.session.library);
        let request = ThumbRequest::for_cell(ICON_SIDE, ctx.pixels_per_point());
        for entry in catalog.iter().filter(|entry| bindable(entry)) {
            row(ui, &command(&entry.id), tr(&entry.label), tr(&entry.category), &[], &mut |ui| picture(ui, &store, &source, &request, &entry.item));
        }
    } else {
        let mut unavailable = false;
        for (group, action, keys) in crate::shortcuts_list::fixed(platform.is_mac()) {
            let missing = group == "Unavailable";
            let (group, action, keys) = (tr(group), tr(action), tr(keys));
            if matches(action, group) && keys_match(keys) {
                if missing && !unavailable && found {
                    let _ = Divider::horizontal().show(ui);
                }
                unavailable = missing;
                found = true;
                Grid::new(&REFERENCE_COLUMNS).fill_width().show(ui, |ui, _| {
                    let _ = Text::new(action).show(ui);
                    let _ = Text::new(group).shade(Shade::Muted).show(ui);
                    let _ = Text::new(keys).show(ui);
                });
            }
        }
    }
    if !found {
        let _ = Text::new(tr("No matching shortcuts")).shade(Shade::Muted).show(ui);
    }

    let mut changed = false;
    if let Some((command, chord)) = pressed {
        changed |= take_chord(app, &ctx, &command, chord);
    }
    if started.is_some() {
        app.ui.preferences.capturing = started;
    }
    if clear && let Some(draft) = app.ui.preferences.draft.as_mut() {
        changed |= clear_nodes(&mut draft.overrides);
    }
    changed
}

/// A node entry's picture, or the flow glyph for an entry without one and while its picture is not ready.
fn picture(ui: &mut Ui, store: &Thumbnails<LibraryThumb>, source: &LibrarySource, request: &ThumbRequest, item: &LibraryItem) {
    let state = match item {
        LibraryItem::Node { def } if def != "dot" => Some(store.state(ui.ctx(), source, &LibraryThumb::Node(def.clone()), request, Priority::VISIBLE)),
        _ => None,
    };
    match state.filter(|state| state.shown().is_some()) {
        Some(state) => {
            let _ = Picture::painter("", ThumbAspect::SQUARE, |cx, rect| {
                store.paint(cx, rect, &state, &ThumbPaint::default());
            })
            .show(ui);
        }
        None => {
            let _ = Icon::new(IconSpec::svg(IconId::new(FLOW_GLYPH))).show(ui);
        }
    }
}

/// A recorded chord replaces the binding. A row reset (None) restores its defaults only if
/// another action has not taken them. Only node creation keys can move between entries.
fn take_chord(app: &mut MaterialCraftApp, ctx: &egui::Context, command: &CommandRef, chord: Option<Chord>) -> bool {
    app.ui.preferences.capturing = None;
    if chord == Some(Chord::plain(Key::Escape)) {
        return false;
    }
    let node = command.id.starts_with(NODE_ADD);
    let clear = chord.is_some_and(|c| c == Chord::plain(Key::Backspace) || c == Chord::plain(Key::Delete));
    if node && (clear || chord.is_none()) {
        return app.ui.preferences.draft.as_mut().and_then(|draft| draft.overrides.remove(&command.key())).is_some();
    }

    let Some(draft) = app.ui.preferences.draft.as_ref() else { return false };
    let Some(live) = craft_ui::runtime::commands::keymap(ctx) else { return false };
    let mut keymap = craft_keymap::Keymap::clone(&live).with_overrides(draft.overrides.clone());
    if node
        && let Some(chord) = chord
        && let Some(holder) = keymap.holder(&chord).filter(|holder| !holder.id.starts_with(NODE_ADD))
    {
        taken(app, &keymap, &holder, chord.display(keymap.platform()));
        return false;
    }

    let keys = match chord {
        Some(_) if clear => Vec::new(),
        Some(chord) => vec![Binding::new(chord)],
        None => live.bindable(command).map_or_else(Vec::new, |def| def.defaults.clone()),
    };
    if let Err(error) = keymap.set_bindings(command, keys, if node { Policy::Steal } else { Policy::Refuse }) {
        if let AssignError::Taken(holders) = &error
            && let Some(holder) = holders.first()
        {
            taken(app, &keymap, &holder.command, holder.binding.trigger.display(keymap.platform()));
        } else {
            app.toast(tr(&error.to_string()).to_owned(), true);
        }
        return false;
    }
    if chord.is_none() {
        keymap.reset(command);
    }
    let Some(draft) = app.ui.preferences.draft.as_mut() else { return false };
    draft.overrides = keymap.overrides().clone();
    true
}

fn taken(app: &mut MaterialCraftApp, keymap: &craft_keymap::Keymap, holder: &CommandRef, text: String) {
    let name = keymap.bindable(holder).map_or_else(|| holder.id.clone(), |def| tr(&def.label).to_owned());
    app.toast(trf("{text} is already the shortcut of {command}", &[("text", &text), ("command", &name)]), true);
}
