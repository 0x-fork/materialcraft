//! Independent views of shared documents. The active tab uses the live editor; inactive tabs hold only view state.

use super::{graph_header::Segment, graph_parent::GraphParent};
use crate::{MaterialCraftApp, docking::Panel, function::FunctionEditor, pattern::PatternEditor, state::GraphCamera};
use craft_behavior::Selection;
use materialcraft_engine::{AnnotationSelection, AnnotationTarget, GraphTab, GraphTarget, Session, core::NodeId};
use serde_json::{Value, json};
use std::collections::HashMap;

struct Tab {
    id: usize,
    saved: Option<View>,
    pinned: bool,
    floating: bool,
    maximized: bool,
    preview: Option<(u64, u64, Box<MaterialCraftApp>)>,
}

impl Tab {
    fn new(id: usize) -> Self {
        Self { id, saved: None, pinned: false, floating: false, maximized: false, preview: None }
    }
}

pub(crate) struct ViewTabs {
    tabs: Vec<Tab>,
    active: usize,
    next_id: usize,
    navigating: bool,
    last_docked: Option<usize>,
}

impl Default for ViewTabs {
    fn default() -> Self {
        Self { tabs: vec![Tab::new(0)], active: 0, next_id: 1, navigating: false, last_docked: Some(0) }
    }
}

impl ViewTabs {
    pub(crate) fn active_id(&self) -> usize {
        self.tabs[self.active].id
    }

    pub(crate) fn contains(&self, id: usize) -> bool {
        self.tabs.iter().any(|tab| tab.id == id)
    }

    pub(crate) fn pinned(&self, id: usize) -> bool {
        self.tabs.iter().any(|tab| tab.id == id && tab.pinned)
    }

    pub(crate) fn toggle_pin(&mut self, id: usize) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else { return false };
        tab.pinned = !tab.pinned;
        true
    }
}

#[derive(Clone)]
pub(crate) struct View {
    graph: GraphTarget,
    graphs: Vec<GraphTab>,
    parents: Vec<GraphParent>,
    function: Option<FunctionEditor>,
    pattern: Option<PatternEditor>,
    path: Vec<Segment>,
    visited: Vec<Vec<Segment>>,
    camera: GraphCamera,
    camera_rect: egui::Rect,
    frame_all: bool,
    pending_views: Vec<craft_ui::canvas::ViewRequest>,
    selection: Vec<NodeId>,
    inspected: Option<NodeId>,
    wires: Selection<u64>,
    annotation: Option<AnnotationSelection>,
    annotation_target: AnnotationTarget,
    filter: (String, Option<String>),
}

fn root(graph: GraphTarget, parents: &[GraphParent]) -> GraphTarget {
    parents.first().map_or(graph, |p| GraphTarget { document: p.document, graph: p.graph })
}

impl View {
    fn capture(app: &MaterialCraftApp) -> Self {
        let graph = GraphTarget::active(&app.session);
        let mut targets = vec![graph];
        targets.extend(app.graph_parents.iter().map(|p| GraphTarget { document: p.document, graph: p.graph }));
        targets.extend(app.graph.header_path.iter().chain(app.graph.visited_paths.iter().flatten()).map(|s| s.graph));
        targets.sort_by_key(|t| (t.document, t.graph));
        targets.dedup();
        let graphs = targets.into_iter().filter_map(|t| GraphTab::new(t, t.package(&app.session).ok()?)).collect();
        Self {
            graph,
            graphs,
            parents: app.graph_parents.clone(),
            function: app.function_editor.clone(),
            pattern: app.pattern_editor.clone(),
            path: app.graph.header_path.clone(),
            visited: app.graph.visited_paths.clone(),
            camera: app.ui.graph_camera,
            camera_rect: app.graph.camera_rect,
            frame_all: app.ui.frame_all,
            pending_views: app.graph.pending_views.clone(),
            selection: app.session.selection.clone(),
            inspected: app.graph.inspected_node,
            wires: app.graph.selected_wires.clone(),
            annotation: app.session.annotation_selection,
            annotation_target: app.graph.annotation_target.clone(),
            filter: (app.graph.filter.text.clone(), app.graph.filter.kind.clone()),
        }
    }

    fn refresh(&mut self, session: &Session, reload: Option<u64>) -> bool {
        let mut remap = HashMap::new();
        self.graphs.retain_mut(|graph| {
            let old = graph.target;
            if reload == Some(old.document) {
                graph.package_replaced();
            }
            let Some(updated) = old.package(session).ok().and_then(|p| graph.clone().follow(p)) else { return false };
            remap.insert(old, updated.target);
            *graph = updated;
            true
        });
        let Some(&graph) = remap.get(&self.graph) else { return false };
        self.graph = graph;
        let update_editors = |index, function: &mut Option<FunctionEditor>, pattern: &mut Option<PatternEditor>| {
            if let Some(editor) = function {
                editor.graph = index;
            }
            if let Some(editor) = pattern {
                editor.graph = index;
            }
        };
        update_editors(graph.graph, &mut self.function, &mut self.pattern);
        for parent in &mut self.parents {
            let Some(updated) = remap.get(&GraphTarget { document: parent.document, graph: parent.graph }) else { return false };
            parent.graph = updated.graph;
            update_editors(parent.graph, &mut parent.function, &mut parent.pattern);
        }
        let update_path = |route: &mut Vec<Segment>| {
            route.truncate(route.iter().take_while(|segment| remap.contains_key(&segment.graph)).count());
            for segment in route {
                segment.graph = remap[&segment.graph];
            }
        };
        update_path(&mut self.path);
        for route in &mut self.visited {
            update_path(route);
        }
        self.visited.retain(|route| route.len() > 1);
        true
    }

    fn restore(self, app: &mut MaterialCraftApp) {
        app.graph_parents = self.parents;
        app.function_editor = self.function;
        app.pattern_editor = self.pattern;
        app.graph.header_path = self.path;
        app.graph.visited_paths = self.visited;
        app.graph.header_revision = None;
        app.ui.graph_camera = self.camera;
        app.graph.camera_rect = self.camera_rect;
        app.graph.framed_graph = Some(self.graph.graph);
        app.ui.frame_all = self.frame_all;
        app.graph.pending_views = self.pending_views;
        let has_node = |id: &NodeId| {
            app.session
                .graph()
                .is_ok_and(|g| g.function.as_ref().map_or_else(|| g.node(*id).is_ok(), |f| u32::try_from(id.0).ok().is_some_and(|id| f.node(id).is_some())))
        };
        let mut selection = self.selection;
        selection.retain(has_node);
        app.graph.inspected_node = self.inspected.filter(has_node);
        app.session.selection = selection;
        app.graph.selected_wires = self.wires;
        app.graph.annotation_target = self.annotation_target.clone();
        app.session.annotation_target = self.annotation_target;
        app.session.annotation_selection =
            self.annotation.filter(|picked| app.session.annotation_target.items(&app.session).is_ok_and(|items| picked.exists(&items)));
        app.graph.filter = Default::default();
        (app.graph.filter.text, app.graph.filter.kind) = self.filter;
        app.graph.cancel_drag();
        app.inspected_graph = None;
        app.inspected_folder = None;
        crate::properties::clear_breadcrumb(app);
        app.reconcile_editors();
        if let Some(editor) = &mut app.function_editor
            && let Some(graph) = editor.command_target().and_then(|target| target.current(&app.session).ok())
        {
            editor.selection.retain(|id| graph.node(*id).is_some());
            editor.inspected_node = editor.inspected_node.filter(|id| graph.node(*id).is_some());
        }
        if let Some(editor) = &mut app.pattern_editor
            && let Some(graph) = app.session.graph().ok().and_then(|g| crate::properties::pattern_graph(g, editor.node))
        {
            editor.selection.retain(|id| graph.nodes.iter().any(|node| node.id == *id));
            editor.inspected_node = editor.inspected_node.filter(|id| graph.nodes.iter().any(|node| node.id == *id));
        }
        if !is_floating(app, app.view_tabs.active_id()) {
            app.ui.dock.focus(Panel::Graph);
        }
    }
}

impl Tab {
    fn graph(&self, app: &MaterialCraftApp) -> GraphTarget {
        self.saved.as_ref().map_or_else(|| GraphTarget::active(&app.session), |view| view.graph)
    }
    fn root(&self, app: &MaterialCraftApp) -> GraphTarget {
        self.saved.as_ref().map_or_else(|| root(GraphTarget::active(&app.session), &app.graph_parents), |view| root(view.graph, &view.parents))
    }
}

pub(crate) fn multiple(app: &MaterialCraftApp) -> bool {
    app.view_tabs.tabs.len() > 1
}

pub(crate) fn is_floating(app: &MaterialCraftApp, id: usize) -> bool {
    app.view_tabs.tabs.iter().any(|tab| tab.id == id && tab.floating)
}

pub(crate) fn floating_ids(app: &MaterialCraftApp) -> Vec<usize> {
    app.view_tabs.tabs.iter().filter(|tab| tab.floating).map(|tab| tab.id).collect()
}

pub(crate) fn docked_id(app: &MaterialCraftApp) -> Option<usize> {
    let tabs = &app.view_tabs;
    let current = &tabs.tabs[tabs.active];
    if !current.floating {
        return Some(current.id);
    }
    tabs.last_docked
        .filter(|id| tabs.tabs.iter().any(|tab| tab.id == *id && !tab.floating))
        .or_else(|| tabs.tabs.iter().find(|tab| !tab.floating).map(|tab| tab.id))
}

pub(crate) fn toggle_float(app: &mut MaterialCraftApp, id: usize) -> bool {
    let Some(tab) = app.view_tabs.tabs.iter_mut().find(|tab| tab.id == id) else { return false };
    tab.floating = !tab.floating;
    tab.maximized = false;
    if !tab.floating {
        app.ui.dock.graph_detached = false;
        app.view_tabs.last_docked = Some(id);
        activate(app, id);
        app.ui.dock.focus(Panel::Graph);
    } else if docked_id(app).is_none() {
        app.ui.dock.graph_detached = app.ui.dock.hide_graph();
    }
    true
}

pub(crate) fn maximized(app: &MaterialCraftApp, id: usize) -> bool {
    app.view_tabs.tabs.iter().any(|tab| tab.id == id && tab.maximized)
}

pub(crate) fn toggle_maximized(app: &mut MaterialCraftApp, id: usize) -> bool {
    let Some(tab) = app.view_tabs.tabs.iter_mut().find(|tab| tab.id == id) else { return false };
    tab.maximized = !tab.maximized;
    true
}

/// Draw the active view against the editing session. An inactive, visible canvas reads a cached
/// snapshot so repainting another window cannot finish a drag, select a node, or restart a cook.
/// The host requests activation on input before dispatching that input to the live editor.
pub(crate) fn show_in(app: &mut MaterialCraftApp, id: usize, focused: bool, draw: impl FnOnce(&mut MaterialCraftApp)) {
    if focused && !activate(app, id) {
        return;
    }
    if app.view_tabs.active_id() == id {
        draw(app);
        return;
    }
    let Some(tab) = app.view_tabs.tabs.iter_mut().find(|tab| tab.id == id) else { return };
    let revision = app.session.revision();
    let library = app.session.library_generation();
    if tab.preview.as_ref().is_none_or(|(r, l, _)| (*r, *l) != (revision, library)) {
        let Some(view) = tab.saved.as_ref() else { return };
        let documents: Vec<_> = view.graphs.iter().map(|graph| graph.target.document).collect();
        let Ok(snapshot) = app.session.graph_view_snapshot(view.graph, &documents) else { return };
        let mut preview = if let Some((_, _, mut previous)) = tab.preview.take() {
            previous.session = snapshot;
            previous.ui.prefs.clone_from(&app.ui.prefs);
            previous.graph = Default::default();
            previous
        } else {
            Box::new(MaterialCraftApp::headless(snapshot, app.ui.clone()))
        };
        preview.view_tabs.tabs[0].id = id;
        view.clone().restore(&mut preview);
        tab.preview = Some((revision, library, preview));
    }
    if let Some((_, _, preview)) = &mut tab.preview {
        draw(preview);
    }
}

pub(crate) fn tabs(app: &MaterialCraftApp) -> Vec<(usize, String, bool)> {
    app.view_tabs
        .tabs
        .iter()
        .filter_map(|tab| {
            let graph = tab.root(app).get(&app.session).ok()?;
            Some((tab.id, graph.display_name().to_owned(), tab.saved.is_none()))
        })
        .collect()
}

pub(crate) fn inspect(app: &MaterialCraftApp) -> Value {
    let packages = app.session.open_packages();
    Value::Array(app.view_tabs.tabs.iter().filter_map(|tab| {
        if !tab.floating && !app.ui.dock.is_open(Panel::Graph) {
            return None;
        }
        let at = tab.graph(app);
        let root = tab.root(app);
        let graph = at.get(&app.session).ok()?;
        let modified = packages.iter().find(|p| p.0 == at.document)?.3;
        let (function, pattern) = tab.saved.as_ref().map_or((app.function_editor.as_ref(), app.pattern_editor.as_ref()), |v| (v.function.as_ref(), v.pattern.as_ref()));
        Some(json!({"id":tab.id,"active":tab.saved.is_none(),"pinned":tab.pinned,"floating":tab.floating,"document":at.document,"graph":at.graph,"name":graph.name,"path":graph.sbs_path(),"modified":modified,
            "rootDocument":root.document,"rootGraph":root.graph,"label":root.get(&app.session).ok()?.display_name(),
            "embeddedFunction":function.and_then(|f| f.command_target()),"pattern":pattern.map(|p| p.node)}))
    }).collect())
}

pub(crate) fn duplicate_current(app: &mut MaterialCraftApp) -> bool {
    if app.session.graph().is_err() || !app.session.has_package() {
        return false;
    }
    crate::edit_commit::flush_pending_text(app);
    let saved = View::capture(app);
    let ok = append(&mut app.view_tabs, saved);
    if ok {
        app.ui.dock.graph_detached = false;
        app.ui.dock.focus(Panel::Graph);
    }
    ok
}

fn append(tabs: &mut ViewTabs, saved: View) -> bool {
    let Some(next) = tabs.next_id.checked_add(1) else { return false };
    tabs.tabs[tabs.active].saved = Some(saved);
    tabs.active = tabs.tabs.len();
    tabs.tabs.push(Tab::new(tabs.next_id));
    tabs.last_docked = Some(tabs.next_id);
    tabs.next_id = next;
    true
}

/// An internal tab switch or breadcrumb jump navigates the current view even when it is pinned.
pub(super) fn navigate(app: &mut MaterialCraftApp, command: &str, params: Value) -> Option<Value> {
    let previous = std::mem::replace(&mut app.view_tabs.navigating, true);
    let result = app.run(command, params);
    app.view_tabs.navigating = previous;
    result
}

pub(crate) fn activate(app: &mut MaterialCraftApp, id: usize) -> bool {
    let Some(index) = app.view_tabs.tabs.iter().position(|tab| tab.id == id) else { return false };
    if index == app.view_tabs.active {
        return true;
    }
    crate::edit_commit::flush_pending_text(app);
    let Some(view) = app.view_tabs.tabs[index].saved.take() else { return false };
    let before = View::capture(app);
    if view.graph != GraphTarget::active(&app.session)
        && navigate(app, "graph.open", json!({"document":view.graph.document,"graph":view.graph.graph})).is_none()
    {
        app.view_tabs.tabs[index].saved = Some(view);
        return false;
    }
    let tabs = &mut app.view_tabs;
    tabs.tabs[tabs.active].saved = Some(before);
    tabs.tabs[index].preview = None;
    tabs.active = index;
    if !tabs.tabs[index].floating {
        tabs.last_docked = Some(id);
    }
    view.restore(app);
    true
}

pub(crate) fn close(app: &mut MaterialCraftApp, id: usize) -> bool {
    let Some(index) = app.view_tabs.tabs.iter().position(|tab| tab.id == id) else { return false };
    if app.view_tabs.tabs.len() == 1 {
        return false;
    }
    if index == app.view_tabs.active {
        let document = app.view_tabs.tabs[index].graph(app).document;
        let mut candidates = app.view_tabs.tabs[index + 1..].iter().chain(app.view_tabs.tabs[..index].iter().rev());
        let Some(next) = candidates.clone().find(|tab| tab.graph(app).document == document).or_else(|| candidates.next()) else { return false };
        if !activate(app, next.id) {
            return false;
        }
    }
    app.view_tabs.tabs.remove(index);
    if index < app.view_tabs.active {
        app.view_tabs.active -= 1;
    }
    if docked_id(app).is_none() && app.ui.dock.is_open(Panel::Graph) {
        app.ui.dock.graph_detached = app.ui.dock.hide_graph();
    }
    true
}

pub(crate) fn reveal(app: &mut MaterialCraftApp) {
    if app.ui.dock.graph_detached {
        let id = app.view_tabs.active_id();
        toggle_float(app, id);
    } else {
        app.ui.dock.focus(Panel::Graph);
    }
}

pub(crate) fn enabled(app: &MaterialCraftApp, command: &str) -> Option<bool> {
    match command {
        "graph.tab.next" | "graph.tab.previous" | "graph.tab.close" => Some(app.view_tabs.tabs.len() > 1),
        "ui.graph.openTab" => Some(app.session.has_package() && app.session.graph().is_ok()),
        _ => None,
    }
}

pub(crate) fn ui_command(app: &mut MaterialCraftApp, ctx: &egui::Context, command: &str, params: &Value) -> Option<Result<Value, String>> {
    let index = |key| params.get(key).and_then(Value::as_u64).and_then(|id| usize::try_from(id).ok());
    let success = match command {
        "ui.graph.openTab" => {
            let depth = index("breadcrumb");
            if params.get("breadcrumb").is_some() && depth.is_none() {
                return Some(Err("breadcrumb must be a nonnegative index".into()));
            }
            super::graph_header::open_tab(app, ctx, depth)
        }
        "ui.graph.activateTab" => index("tab").is_some_and(|id| activate(app, id)),
        _ => return None,
    };
    Some(if success { Ok(json!({"tab":app.view_tabs.active_id()})) } else { Err("no such graph tab or breadcrumb".into()) })
}

pub(crate) fn run(app: &mut MaterialCraftApp, command: &str, parameters: &Value) -> Option<Result<Value, String>> {
    let forward = match command {
        "graph.tab.next" => Some(true),
        "graph.tab.previous" => Some(false),
        "graph.tab.close" => None,
        _ => return None,
    };
    let tabs = &app.view_tabs;
    if tabs.tabs.len() < 2 {
        return Some(Err("no other graph tab is open; the last tab stays open".into()));
    }
    if let Some(forward) = forward {
        let count = tabs.tabs.len();
        let index = if forward { (tabs.active + 1) % count } else { (tabs.active + count - 1) % count };
        let id = tabs.tabs[index].id;
        return Some(if activate(app, id) {
            Ok(json!({"tab":id,"document":app.session.document_id,"graph":app.session.graph}))
        } else {
            Err("the graph tab is no longer available".into())
        });
    }
    let id = if let Some(id) = parameters.get("tab") {
        id.as_u64().and_then(|id| usize::try_from(id).ok())
    } else if parameters.get("document").is_some() || parameters.get("graph").is_some() {
        let resolved = GraphTarget::resolve(&app.session, parameters);
        match resolved {
            Ok(target) => std::iter::once(&tabs.tabs[tabs.active]).chain(&tabs.tabs).find(|tab| tab.graph(app) == target).map(|tab| tab.id),
            Err(error) => return Some(Err(error.to_string())),
        }
    } else {
        Some(tabs.active_id())
    };
    Some(if id.is_some_and(|id| close(app, id)) { Ok(json!({"tabs":app.view_tabs.tabs.len()})) } else { Err("no such graph tab".into()) })
}

/// Reconcile inactive documents on structural edits. Removing a parent also removes views that depended on that parent.
pub(crate) fn reconcile(app: &mut MaterialCraftApp, command: &str) {
    let tabs = &mut app.view_tabs;
    if tabs.tabs.len() < 2 {
        return;
    }
    if !matches!(
        command,
        "graph.rename" | "graph.duplicate" | "graph.delete" | "edit.undo" | "edit.redo" | "file.reload" | "file.open" | "file.new" | "explorer.paste"
    ) && !command.starts_with("package.")
        && !command.starts_with("folder.")
    {
        return;
    }
    let active = tabs.active_id();
    let reload = (command == "file.reload").then_some(app.session.document_id);
    tabs.tabs.retain_mut(|tab| tab.saved.as_mut().is_none_or(|view| view.refresh(&app.session, reload)));
    tabs.active = tabs.tabs.iter().position(|tab| tab.id == active).unwrap_or(0);
}

pub(crate) enum BeforeEdit {
    Navigation(View),
    Structural(View),
}

/// Capture the old view before the engine switches or removes its graph.
pub(crate) fn before_edit(app: &MaterialCraftApp, command: &str) -> Option<BeforeEdit> {
    if !app.view_tabs.navigating
        && app.view_tabs.pinned(app.view_tabs.active_id())
        && matches!(command, "graph.open" | "graph.duplicate" | "package.activate" | "file.new" | "file.newPackage" | "file.open")
    {
        return Some(BeforeEdit::Navigation(View::capture(app)));
    }
    (multiple(app) && matches!(command, "graph.delete" | "folder.remove" | "package.close" | "file.reload")).then(|| BeforeEdit::Structural(View::capture(app)))
}

pub(crate) fn after_edit(app: &mut MaterialCraftApp, command: &str, before: Option<BeforeEdit>) {
    if matches!(command, "graph.open" | "file.open" | "file.new" | "file.newPackage") && !app.ui.dock.is_open(Panel::Graph) {
        app.ui.dock.focus(Panel::Graph);
    }
    let Some(before) = before else { return };
    let mut before = match before {
        BeforeEdit::Navigation(view) => {
            if view.graph != GraphTarget::active(&app.session) || view.function.is_some() || view.pattern.is_some() || !view.parents.is_empty() {
                let tabs = &mut app.view_tabs;
                if let Some(next) = tabs.tabs.iter().rposition(|tab| !tab.pinned && !tab.floating) {
                    tabs.tabs[tabs.active].saved = Some(view);
                    tabs.active = next;
                    tabs.tabs[next].saved = None;
                    tabs.tabs[next].preview = None;
                    tabs.last_docked = Some(tabs.tabs[next].id);
                } else {
                    append(tabs, view);
                }
                if app.ui.dock.graph_detached {
                    app.ui.dock.graph_detached = false;
                    app.ui.dock.focus(Panel::Graph);
                }
            }
            return;
        }
        BeforeEdit::Structural(view) => view,
    };
    let reload = (command == "file.reload").then_some(app.session.document_id);
    if before.refresh(&app.session, reload) {
        if before.graph == GraphTarget::active(&app.session) {
            before.restore(app);
        }
    } else if app.view_tabs.tabs.len() > 1 {
        close(app, app.view_tabs.active_id());
    }
}
