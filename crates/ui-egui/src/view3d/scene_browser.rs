//! The scene hierarchy beside the 3D viewport.
use std::collections::BTreeSet;

use craft_behavior::{DisplayOrder, IconId, ItemSource, Selection, SelectionChange};
use craft_ui::contract::{ActivateOn, Bind, CollectionEvent, RowHeight, SelectMode, ShowCollection as _};
use craft_ui::list::{List, ListRow};
use egui::Ui;
use materialcraft_engine::geom::view::PARAMETERS;

use super::Subject;
use crate::MaterialCraftApp;
use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Item {
    Root,
    Camera,
    Environment,
    Light(usize),
    Object,
    Mesh,
    Materials,
    Material(usize),
    Input(usize, &'static str),
}

pub(super) struct Browser {
    selected: Option<Item>,
    open: BTreeSet<Item>,
}

impl Default for Browser {
    fn default() -> Self {
        Self { selected: None, open: BTreeSet::from([Item::Root]) }
    }
}

struct SceneRow {
    item: Item,
    name: String,
    icon: &'static str,
    depth: usize,
    open: Option<bool>,
}

#[derive(Default)]
struct Rows(Vec<SceneRow>);

impl Rows {
    fn leaf(&mut self, item: Item, depth: usize, icon: &'static str, name: String) {
        self.0.push(SceneRow { item, name, icon, depth, open: None });
    }

    fn branch(&mut self, browser: &Browser, item: Item, depth: usize, icon: &'static str, name: String) -> bool {
        let open = browser.open.contains(&item);
        self.0.push(SceneRow { item, name, icon, depth, open: Some(open) });
        open
    }

    fn of(app: &MaterialCraftApp) -> Self {
        let browser = &app.view3d.browser;
        let mut rows = Self::default();
        if !rows.branch(browser, Item::Root, 0, "tree-structure", tr("Root").to_string()) {
            return rows;
        }
        rows.leaf(Item::Camera, 1, "video-camera", tr("Camera").to_string());
        rows.leaf(Item::Environment, 1, "globe-hemisphere-west", tr("Environment").to_string());
        for (index, name) in ["Point Light 1", "Point Light 2"].into_iter().enumerate() {
            if app.session.view3d.lights[index].enabled {
                rows.leaf(Item::Light(index), 1, "lightbulb", tr(name).to_string());
            }
        }
        if rows.branch(browser, Item::Object, 1, "cube", super::scene_label(app)) {
            rows.leaf(Item::Mesh, 2, "cube", tr("Mesh").to_string());
        }
        if rows.branch(browser, Item::Materials, 1, "folder", tr("Materials").to_string()) {
            let view = &app.session.view3d;
            let materials =
                std::iter::once((tr("Default").to_string(), view.shader)).chain(view.materials.iter().map(|material| (material.name.clone(), material.shader)));
            for (index, (name, shader)) in materials.enumerate() {
                if rows.branch(browser, Item::Material(index), 2, "palette", name) {
                    for parameter in PARAMETERS.iter().filter(|p| p.applies_to(shader) && p.usage.is_some()) {
                        rows.leaf(Item::Input(index, parameter.id), 3, "image", tr(parameter.label).to_string());
                    }
                }
            }
        }
        rows
    }
}

impl DisplayOrder<Item> for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn key(&self, at: usize) -> Item {
        self.0[at].item
    }
    fn index_of(&self, key: &Item) -> Option<usize> {
        self.0.iter().position(|row| &row.item == key)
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

impl ItemSource<Item> for Rows {}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let rows = Rows::of(app);
    let selection = app.view3d.browser.selected.filter(|key| rows.index_of(key).is_some()).map_or_else(Selection::default, Selection::single);
    let tree =
        List::new(tr("Scene")).tree(true).select(SelectMode::Single).activate(ActivateOn::Click).row_height(RowHeight::Text).selection(Bind::given(selection));
    let out = tree.show_items(ui, &rows, &mut |_, cell| {
        let row = &rows.0[cell.at];
        let item = ListRow::new(row.name.clone()).icon(IconId::new(row.icon).into()).depth(row.depth);
        if let Some(open) = row.open { item.group(open) } else { item }
    });
    for event in out.events {
        match event {
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                app.view3d.browser.selected = keys.last().copied();
            }
            CollectionEvent::Open(change) => {
                if change.open {
                    app.view3d.browser.open.insert(change.key);
                } else {
                    app.view3d.browser.open.remove(&change.key);
                }
            }
            CollectionEvent::Activate(key) => {
                app.view3d.browser.selected = Some(key);
                match key {
                    Item::Camera => super::inspect(app, Subject::Camera),
                    Item::Environment => super::inspect(app, Subject::Environment),
                    Item::Light(_) => super::inspect(app, Subject::Lights),
                    Item::Mesh => {
                        app.view3d.selected = true;
                        super::inspect(app, Subject::Mesh);
                    }
                    Item::Material(index) | Item::Input(index, _) => {
                        app.view3d.material_index = index;
                        super::inspect(app, Subject::Material);
                    }
                    Item::Root | Item::Object | Item::Materials => {}
                }
            }
            _ => {}
        }
    }
}
