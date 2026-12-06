use super::{ExplorerState, ExplorerTarget, context_menu};
use crate::{MaterialCraftApp, graph_drag_payload::GraphDragPayload, i18n::tr};
use craft_behavior::{DisplayOrder, EditEvent, IconId, ItemSource, Selection, SelectionChange};
use craft_theme::variant::Tone;
use craft_ui::{
    contract::{
        Bind, CollectionEvent, DropAt, DropKind, DropPlace, HoverKeys, LeadSource, ListDrag, Props as _, SelectMode, ShowCollection as _, ShowContainer as _,
    },
    list::{List, ListRow},
    menu::Menu,
    primitives::IconSpec,
};
use egui::Ui;
use materialcraft_engine::{
    GraphTarget, Session,
    core::{NodeId, Package},
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

/// What one pass of the tree asks the Explorer to do once the list has been shown.
#[derive(Default)]
pub(super) struct Output {
    /// A row command to run on its target: a double click or Enter, or Delete.
    pub action: Option<(ExplorerTarget, &'static str)>,
    /// A port row was activated: its document, graph and node.
    pub opened_node: Option<(u64, usize, NodeId)>,
    /// A drop onto a package or folder row: the target moved and the folder it moves to.
    pub movement: Option<(ExplorerTarget, String)>,
    /// A graph row was picked.
    pub inspected_graph: Option<GraphTarget>,
    /// A folder row was picked: its document and path.
    pub inspected_folder: Option<(u64, String)>,
    /// A rename the in-place editor committed.
    pub renamed: Option<(ExplorerTarget, String)>,
}

/// One row of the tree.
struct Row {
    target: ExplorerTarget,
    name: String,
    icon: &'static str,
    depth: usize,
    has_children: bool,
    open: bool,
    warning: String,
    /// The package's saved path, shown as the row's hover text.
    path: Option<String>,
}

/// The rows of every open package, in display order; rebuilt each pass from the session.
struct ExplorerRows {
    rows: Vec<Row>,
    /// Each row's place in `rows`, so drawing a row finds it without a scan.
    index: HashMap<ExplorerTarget, usize>,
    /// The `.sbs` path of each graph row, which a graph drag carries.
    graph_paths: Arc<HashMap<ExplorerTarget, String>>,
}

/// One package's walk: what its folders and graphs need to build rows.
struct Walk<'a> {
    document: u64,
    package: &'a Package,
    folders: BTreeSet<String>,
    warnings: Vec<String>,
    closed: &'a HashSet<ExplorerTarget>,
}

/// The name a package's row shows: its file name, else the package name, with `*` while it has unsaved changes.
pub(crate) fn package_row_name(package: &materialcraft_engine::core::Package, path: Option<&str>, modified: bool) -> String {
    let name = path.and_then(|path| path.rsplit(['/', '\\']).next()).unwrap_or(&package.name);
    format!("{name}{}", if modified { "*" } else { "" })
}

impl ExplorerRows {
    fn new(session: &Session, closed: &HashSet<ExplorerTarget>) -> Self {
        let mut rows = Vec::new();
        let mut graph_paths = HashMap::new();
        for (document, package, path, modified) in session.open_packages() {
            for (index, graph) in package.graphs.iter().enumerate() {
                graph_paths.insert(ExplorerTarget::Graph { document, index }, graph.sbs_path());
            }
            let warnings: Vec<String> = package
                .graphs
                .iter()
                .map(|graph| {
                    materialcraft_engine::function_inspection::warnings(graph).into_iter().flat_map(|(_, messages)| messages).collect::<Vec<_>>().join("\n")
                })
                .collect();
            let package_warning = warnings.iter().filter(|warning| !warning.is_empty()).cloned().collect::<Vec<_>>().join("\n");
            let name = package_row_name(package, path, modified);
            let walk = Walk { document, package, folders: package.folder_paths(), warnings, closed };
            let target = ExplorerTarget::Package { document };
            let mut children = Vec::new();
            walk.level(&mut children, "", 1);
            let open = !closed.contains(&target);
            rows.push(Row {
                target,
                name,
                icon: "package",
                depth: 0,
                has_children: !children.is_empty(),
                open,
                warning: package_warning,
                path: path.map(str::to_string),
            });
            if open {
                rows.append(&mut children);
            }
        }
        let index = rows.iter().enumerate().map(|(at, row)| (row.target.clone(), at)).collect();
        ExplorerRows { rows, index, graph_paths: Arc::new(graph_paths) }
    }

    fn row(&self, key: &ExplorerTarget) -> ListRow<'static> {
        let Some(row) = self.index.get(key).and_then(|at| self.rows.get(*at)) else { return ListRow::spacer() };
        let line = ListRow::new(row.name.clone()).depth(row.depth).icon(IconSpec::svg(IconId::new(row.icon)));
        let line = if row.has_children { line.group(row.open) } else { line };
        let line = match &row.path {
            Some(path) => line.tooltip(path.clone()),
            None => line,
        };
        if row.warning.is_empty() { line } else { line.trailing_icon(IconSpec::svg(IconId::new("warning")), row.warning.clone()).trailing_tone(Tone::Warn) }
    }
}

impl Walk<'_> {
    /// The rows under `parent` (a folder path, "" for the package), at row depth `depth`.
    fn level(&self, rows: &mut Vec<Row>, parent: &str, depth: usize) {
        // Imported paths are bounded too, but UI inspection can supply arbitrary state
        if depth > 65 {
            return;
        }
        let (document, package) = (self.document, self.package);
        for folder in self.folders.iter().filter(|path| path.rsplit_once('/').map_or("", |(parent, _)| parent) == parent) {
            // The implicit Resources group is hidden until it contains assets or subfolders
            if folder.eq_ignore_ascii_case("Resources")
                && !package.resources.iter().any(|resource| resource.folder == *folder || resource.folder.starts_with(&format!("{folder}/")))
                && !self.folders.iter().any(|path| path.starts_with(&format!("{folder}/")))
            {
                continue;
            }
            let target = ExplorerTarget::Folder { document, path: folder.clone() };
            let mut children = Vec::new();
            self.level(&mut children, folder, depth + 1);
            let open = !self.closed.contains(&target);
            rows.push(Row {
                name: folder.rsplit('/').next().unwrap_or(folder).to_string(),
                target,
                icon: "folder",
                depth,
                has_children: !children.is_empty(),
                open,
                warning: String::new(),
                path: None,
            });
            if open {
                rows.append(&mut children);
            }
        }
        for resource in package.resources.iter().filter(|resource| resource.folder == parent) {
            rows.push(Row {
                target: ExplorerTarget::Resource { document, name: resource.name.clone() },
                name: resource.name.clone(),
                icon: "image",
                depth,
                has_children: false,
                open: false,
                warning: if resource.bytes.is_empty() { tr("Missing resource").to_string() } else { String::new() },
                path: None,
            });
        }
        for (index, graph) in package.graphs.iter().enumerate().filter(|(_, graph)| graph.folder == parent) {
            let target = ExplorerTarget::Graph { document, index };
            let mut children = Vec::new();
            if graph.function.is_none() {
                for node in graph.nodes.iter().filter(|node| matches!(node.def.as_str(), "output" | "input_color" | "input_grayscale" | "input_value")) {
                    children.push(Row {
                        target: ExplorerTarget::Node { document, graph: index, node: node.id },
                        name: crate::graph::node_label(node),
                        icon: if node.def == "input_value" { "function" } else { "image" },
                        depth: depth + 1,
                        has_children: false,
                        open: false,
                        warning: String::new(),
                        path: None,
                    });
                }
            }
            let open = !self.closed.contains(&target);
            rows.push(Row {
                name: graph.name.clone(),
                icon: if graph.function.is_some() { "function" } else { "tree-structure" },
                depth,
                has_children: !children.is_empty(),
                open,
                warning: self.warnings.get(index).cloned().unwrap_or_default(),
                path: None,
                target,
            });
            if open {
                rows.append(&mut children);
            }
        }
    }
}

impl DisplayOrder<ExplorerTarget> for ExplorerRows {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn key(&self, at: usize) -> ExplorerTarget {
        self.rows[at].target.clone()
    }

    fn depth(&self, at: usize) -> usize {
        self.rows[at].depth
    }

    fn has_children(&self, at: usize) -> bool {
        self.rows[at].has_children
    }

    fn open(&self, at: usize) -> bool {
        self.rows[at].open
    }

    /// The row's name, which the rename field opens with and is named by.
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        Some(self.rows[at].name.as_str().into())
    }
}

impl ItemSource<ExplorerTarget> for ExplorerRows {}

/// Records a click on a row: it is selected, and a graph or folder row is inspected.
fn pick(state: &mut ExplorerState, out: &mut Output, target: ExplorerTarget) {
    match &target {
        ExplorerTarget::Graph { document, index } => out.inspected_graph = Some(GraphTarget { document: *document, graph: *index }),
        ExplorerTarget::Folder { document, path } => out.inspected_folder = Some((*document, path.clone())),
        _ => {}
    }
    state.selected = Some(target);
}

/// The id the tree's `List` is built with, which a rename request names.
pub(super) fn list_id() -> egui::Id {
    egui::Id::NULL.with("materialcraft.explorer.tree")
}

/// Whether a drop can land on the row: packages and folders take drops.
fn takes_drops(target: &ExplorerTarget) -> bool {
    matches!(target, ExplorerTarget::Package { .. } | ExplorerTarget::Folder { .. })
}

/// Shows the open packages as one tree list and reports what the user did.
pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) -> Output {
    let mut out = Output::default();
    // The List reads Backspace as Delete too; only Delete removes an Explorer row, so Backspace is withdrawn before it.
    let mut intents = craft_ui::runtime::keys::intents_of(ui.ctx(), Some(list_id()), false);
    if intents.take_exact(&craft_ui::runtime::keys::Intent::delete(false, craft_behavior::Granularity::Unit)) {
        craft_ui::runtime::keys::settle(ui.ctx(), Some(list_id()), &intents);
    }
    let list = {
        let session = &app.session;
        let state = &app.ui.explorer;
        let rows = ExplorerRows::new(session, &state.closed);
        // The shown selection is derived each pass: the picked row, else the open graph.
        let selected = state.selected.clone().or_else(|| {
            let open = ExplorerTarget::Graph { document: session.document_id, index: session.graph };
            rows.index.contains_key(&open).then_some(open)
        });
        let mut selection = selected.map_or_else(Selection::default, Selection::single);
        let paths = Arc::clone(&rows.graph_paths);
        List::<ExplorerTarget>::new(tr("Explorer"))
            .id(list_id())
            .select(SelectMode::Single)
            .tree(true)
            .rename(true)
            .deletable(true)
            .hover_keys(HoverKeys::ALL)
            .can_rename(|key| match key {
                ExplorerTarget::Graph { .. } => true,
                ExplorerTarget::Folder { .. } => !key.is_resources_root(),
                _ => false,
            })
            .drag_payload(move |drag: &ListDrag<ExplorerTarget>| match &drag.grabbed {
                ExplorerTarget::Graph { document, .. } => paths.get(&drag.grabbed).map(|name| GraphDragPayload { document: *document, name: name.clone() }),
                _ => None,
            })
            .drag_payload(|drag: &ListDrag<ExplorerTarget>| match &drag.grabbed {
                ExplorerTarget::Folder { .. } if !drag.grabbed.is_resources_root() => Some(drag.grabbed.clone()),
                ExplorerTarget::Resource { .. } => Some(drag.grabbed.clone()),
                _ => None,
            })
            .takes_drop(DropKind::new(DropPlace::Onto, |payload: &GraphDragPayload, at: &DropAt<ExplorerTarget>| {
                matches!(at, DropAt::Onto(target) if takes_drops(target) && !target.is_resources() && target.document() == payload.document)
            }))
            .takes_drop(DropKind::new(DropPlace::Onto, |payload: &ExplorerTarget, at: &DropAt<ExplorerTarget>| {
                matches!(at, DropAt::Onto(target) if takes_drops(target) && target.document() == payload.document())
            }))
            .selection(Bind::bound(&mut selection))
            .show_items(ui, &rows, &mut |key, _| rows.row(key))
    };

    let (session, state) = (&app.session, &mut app.ui.explorer);
    for event in list.events {
        match event {
            CollectionEvent::Picked { key, .. } => pick(state, &mut out, key),
            CollectionEvent::Selection { change, by, .. } => {
                let key = match change {
                    SelectionChange::Set(keys) => keys.into_iter().last(),
                    SelectionChange::Toggle(key) => Some(key),
                    _ => None,
                };
                if let Some(key) = key {
                    if matches!(by, LeadSource::Pointer) {
                        pick(state, &mut out, key);
                    } else {
                        state.selected = Some(key);
                    }
                }
            }
            CollectionEvent::ContextMenu(request) => pick(state, &mut out, request.key),
            CollectionEvent::Activate(target) => match target {
                ExplorerTarget::Graph { .. } => out.action = Some((target, "graph.open")),
                ExplorerTarget::Package { .. } | ExplorerTarget::Folder { .. } => out.action = Some((target, "activate")),
                ExplorerTarget::Node { document, graph, node } => out.opened_node = Some((document, graph, node)),
                ExplorerTarget::Resource { .. } => {}
            },
            CollectionEvent::Open(change) => {
                if change.open {
                    state.closed.remove(&change.key);
                } else {
                    state.closed.insert(change.key);
                }
            }
            CollectionEvent::Delete(keys) => {
                // The open graph's highlight stands in for no picked row; only a picked row is deleted.
                let deletion = keys.into_iter().filter(|key| state.selected.as_ref() == Some(key)).find_map(|key| match &key {
                    ExplorerTarget::Graph { .. } => Some((key, "graph.delete")),
                    ExplorerTarget::Folder { .. } if !key.is_resources_root() => Some((key, "folder.remove")),
                    _ => None,
                });
                if deletion.is_some() {
                    out.action = deletion;
                }
            }
            CollectionEvent::Rename(EditEvent::Commit { after, .. }) => out.renamed = Some((after.key, after.name)),
            CollectionEvent::Dropped { at: DropAt::Onto(target), payload, .. } => {
                let Ok(package) = session.package(target.document()) else { continue };
                let Some(parent) = target.folder(package) else { continue };
                if let Some(graph) = payload.get::<GraphDragPayload>()
                    && graph.document == target.document()
                    && let Some((index, _)) = package.graph_by_name(&graph.name)
                {
                    out.movement = Some((ExplorerTarget::Graph { document: graph.document, index }, parent));
                } else if let Some(moved) = payload.get::<ExplorerTarget>()
                    && moved.document() == target.document()
                {
                    out.movement = Some((moved.clone(), parent));
                }
            }
            _ => {}
        }
    }

    // The menu shows in every pass the list reports its request, as `Menu::context` asks.
    if let Some(request) = &list.menu {
        match &request.key {
            ExplorerTarget::Node { document, graph, node } => {
                if *document == app.session.document_id {
                    let rows = crate::material_preview_menu::rows(app, *graph, *node);
                    let _ = Menu::context(tr("Port menu"), &list.response).show(ui, |ui, _| craft_menu::context::rows(ui, &rows));
                }
            }
            target => context_menu::show(ui, &list.response, target, super::graph_path(app, target).as_deref()),
        }
    }
    out
}
