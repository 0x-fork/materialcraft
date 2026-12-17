//! The dock host: every panel (explorer, library, graph, 3D view, 2D view, properties, console,
//! history) is a tab that can be docked, tabbed, resized, floated and closed. craft-ui's dock area
//! (`craft_ui::patterns::dock::DockArea`) draws the frames, tab strips, floating windows and drop
//! previews and owns the gestures; this module names the panels, builds the default arrangement,
//! applies the dock's changes under the graph's rules and hosts the panel bodies.
//!
//! The graph has a dedicated dock group. Its document views can also be detached individually.
//! The layout persists with `UiState` as a craft-behavior `Workspace`.

pub(crate) mod title_actions;
pub(crate) mod title_controls;

use std::sync::Arc;

use craft_behavior::Axis as SplitAxis;
use craft_behavior::dock::{Action, DockPlacement, Layout, Location, Node, PanelState, Permissions, SplitSize};
use craft_host::target::WindowKind;
use craft_tracked::Tracked;
use craft_ui::contract::{Bind, BodyCx, SizeLimits};
use craft_ui::docking::{ColumnCards, DockConfig, DockPanels, DockSource, GroupAt, HeaderPlace, PanelSpec, PanelSpecs, SourceKind};
use craft_ui::patterns::dock::DockArea;
use craft_ui::tabs::PanelTabLook;
use egui::{Ui, vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::MaterialCraftApp;
use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Panel {
    Graph,
    Explorer,
    Library,
    View3d,
    View2d,
    Properties,
    Console,
    History,
}

/// Windows menu items and the panels they show or hide.
pub const VIEWS: [(&str, Panel); 7] = [
    ("ui.view.explorer", Panel::Explorer),
    ("ui.view.properties", Panel::Properties),
    ("ui.view.console", Panel::Console),
    ("ui.view.3d", Panel::View3d),
    ("ui.view.2d", Panel::View2d),
    ("ui.view.library", Panel::Library),
    ("ui.view.history", Panel::History),
];

/// The panel a Windows menu item toggles.
pub fn view_panel(id: &str) -> Option<Panel> {
    VIEWS.iter().find(|(v, _)| *v == id).map(|(_, p)| *p)
}

impl Panel {
    pub const ALL: [Panel; 8] =
        [Panel::Graph, Panel::Explorer, Panel::Library, Panel::View3d, Panel::View2d, Panel::Properties, Panel::Console, Panel::History];

    pub fn name(self) -> &'static str {
        match self {
            Panel::Graph => "Graph",
            Panel::Explorer => "Explorer",
            Panel::Library => "Library",
            Panel::View3d => "3D View",
            Panel::View2d => "2D View",
            Panel::Properties => "Properties",
            Panel::Console => "Console",
            Panel::History => "History",
        }
    }

    /// Where the panel floats when it has never been laid out: `[x, y, width, height]`, cascaded.
    fn float_rect(self) -> Option<[f32; 4]> {
        let slot = match self {
            Panel::Console => 0.0,
            Panel::History => 1.0,
            _ => return None,
        };
        Some([900.0, 120.0 + 50.0 * slot, 420.0, 320.0])
    }
}

/// The saved panel arrangement: craft-ui's workspace over MaterialCraft's panels.
pub type Workspace = craft_behavior::dock::Workspace<Panel>;

/// The graph never moves, floats, closes or takes tabs; panels dock beside it.
pub fn permissions(panel: &Panel) -> Permissions {
    if *panel == Panel::Graph { Permissions::PROTECTED.accepts_splits(true) } else { Permissions::default() }
}

fn tabs(panels: &[Panel]) -> Node<Panel> {
    Node::tabs(panels.to_vec(), 0)
}

fn split(axis: SplitAxis, ratio: f32, first: Node<Panel>, second: Node<Panel>) -> Node<Panel> {
    Node::split(axis, SplitSize::Ratio(ratio), first, second)
}

/// The default: explorer over library on the left; the graph over the 3D and 2D views in the
/// middle; properties on the right. Console and history are closed and open floating.
pub fn default_workspace() -> Workspace {
    use Panel::*;
    let left = split(SplitAxis::Y, 0.36, tabs(&[Explorer]), tabs(&[Library]));
    let views = split(SplitAxis::X, 0.5, tabs(&[View3d]), tabs(&[View2d]));
    let center = split(SplitAxis::Y, 0.52, tabs(&[Graph]), views);
    let root = split(SplitAxis::X, 0.15, left, split(SplitAxis::X, 0.8, center, tabs(&[Properties])));
    let mut hidden = Vec::new();
    for panel in Panel::ALL {
        if let Some([x, y, w, h]) = panel.float_rect() {
            let mut location = Location::new(None, DockPlacement::tab(None));
            location.floating = Some(egui::Rect::from_min_size(egui::pos2(x, y), vec2(w, h)));
            hidden.push((panel, location));
        }
    }
    Workspace::from_parts(Layout::new(Some(root), Vec::new()), hidden, Vec::new())
}

/// A saved graph slot is a dedicated docked group, or has a saved dock location for reopening.
pub fn validate(workspace: &Workspace) -> Result<(), String> {
    workspace.validate().map_err(|error| error.to_string())?;
    let layout = workspace.layout();
    if layout.floating.iter().any(|window| window.column.panels().any(|panel| *panel == Panel::Graph)) {
        return Err("The graph cannot float".into());
    }
    let mut found = workspace.hidden().iter().any(|(panel, location)| *panel == Panel::Graph && location.floating.is_none());
    let mut nodes: Vec<&Node<Panel>> = layout.root.iter().collect();
    while let Some(node) = nodes.pop() {
        match node {
            Node::Split { first, second, .. } => {
                nodes.push(first);
                nodes.push(second);
            }
            Node::Tabs { panels, .. } if panels.contains(&Panel::Graph) => {
                if panels.len() != 1 {
                    return Err("The graph cannot share a tab group".into());
                }
                found = true;
            }
            Node::Stack { entries, .. } if entries.iter().any(|entry| entry.panel == Panel::Graph) => {
                return Err("The graph cannot be collapsed".into());
            }
            Node::Dock { columns, .. } if columns.iter().flat_map(|column| &column.groups).any(|group| group.panels.contains(&Panel::Graph)) => {
                return Err("The graph cannot be in a dock".into());
            }
            _ => {}
        }
    }
    if found { Ok(()) } else { Err("The panel layout must contain the graph".into()) }
}

// ---------------------------------------------------------------------------------------------
// The live dock

/// The dock layout (part of `UiState`; serialized as a craft-behavior `Workspace`).
#[derive(Clone, Debug)]
pub struct Dock {
    /// One `Arc` kept across frames, so the dock area sees a new revision only when the layout changed.
    workspace: Arc<Workspace>,
    /// All graph documents are in floating views and their dock slot is temporarily vacant.
    pub(crate) graph_detached: bool,
    // Maximize changes only the presented layout. The saved workspace keeps its splits and tabs
    maximized: Option<(Panel, Arc<Workspace>)>,
    pub(crate) hovered: Option<Panel>,
    // Visible panel bodies from the last pass, including windows floating over another panel
    bodies: Vec<(Panel, egui::ViewportId, egui::LayerId, egui::Rect)>,
    graph_views: Vec<(usize, egui::LayerId, bool)>,
    /// In native child windows a header decorates the tab bounds reported by the previous window pass.
    group_tabs: Vec<DockSource<Panel>>,
    /// A panel to bring in front of the other floating windows on the next pass.
    raise: Option<Panel>,
    /// A panel whose group takes key focus and shows its tab on the next pass.
    focus: Option<Panel>,
    /// What the dock reads of each panel; not saved.
    pub(crate) specs: Tracked<Specs>,
}

/// Each panel's label, limits and float size, as the dock reads them.
#[derive(Clone, Debug, Default, PartialEq, craft_ui::contract::PlainData)]
pub(crate) struct Specs {
    /// Each panel's tab text, in `Panel::ALL` order.
    labels: [String; 8],
    /// The dock supplies each inactive panel tab's own Close part. Active tabs use the complete title buttons.
    inactive: [bool; 8],
}

impl PanelSpecs<Panel> for Specs {
    fn spec(&self, panel: &Panel) -> PanelSpec {
        let label = Panel::ALL.iter().position(|candidate| candidate == panel).and_then(|index| self.labels.get(index)).cloned().unwrap_or_default();
        let min = if *panel == Panel::Graph { vec2(240.0, 160.0) } else { vec2(120.0, 60.0) };
        // Every body is the app's own egui code, which must run once per pass.
        let spec = PanelSpec::new(label).swatch(None).limits(SizeLimits::at_least(min)).float_size(vec2(420.0, 320.0)).host_body();
        match panel {
            Panel::Graph | Panel::View2d | Panel::View3d => spec.window_kind(WindowKind::Document),
            Panel::History => spec.footer(),
            _ => spec,
        }
    }

    fn permissions(&self, panel: &Panel) -> Permissions {
        let inactive = Panel::ALL.iter().position(|candidate| candidate == panel).is_some_and(|index| self.inactive[index]);
        permissions(panel).closable(inactive && *panel != Panel::Graph)
    }
}

impl Default for Dock {
    fn default() -> Self {
        Dock {
            workspace: Arc::new(default_workspace()),
            graph_detached: false,
            maximized: None,
            hovered: None,
            bodies: Vec::new(),
            graph_views: Vec::new(),
            group_tabs: Vec::new(),
            raise: None,
            focus: None,
            specs: Tracked::default(),
        }
    }
}

impl PartialEq for Dock {
    fn eq(&self, other: &Self) -> bool {
        self.workspace == other.workspace
    }
}

impl Serialize for Dock {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.graph_detached {
            let mut workspace = Workspace::clone(&self.workspace);
            if workspace.set_visible(Panel::Graph, true, None, false, permissions).is_ok() {
                return workspace.serialize(s);
            }
        }
        self.workspace.as_ref().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Dock {
    /// Never fails: a layout that cannot be read or fails the graph's rules is the default.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Dock::from_value(Value::deserialize(d)?))
    }
}

impl Dock {
    /// The dock for a saved layout; the default when it is not a valid workspace.
    pub fn from_value(value: Value) -> Dock {
        let default = default_workspace();
        let loaded = serde_json::from_value::<Workspace>(value).ok();
        let Some(mut workspace) = loaded.filter(|w| validate(w).is_ok()) else { return Dock::default() };
        // An explicitly closed graph title is reopenable even though the dock's generic gestures protect its slot.
        workspace.reconcile(|_| true, |panel| permissions(panel).closable(true), &default);
        if validate(&workspace).is_err() {
            return Dock::default();
        }
        Dock { workspace: Arc::new(workspace), ..Dock::default() }
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn is_open(&self, p: Panel) -> bool {
        self.workspace.layout().contains(&p)
    }

    /// Open and the front tab of its group.
    pub fn is_visible(&self, p: Panel) -> bool {
        self.workspace.layout().panel_state(&p) == PanelState::Front
    }

    pub(crate) fn is_shown(&self, p: Panel) -> bool {
        self.maximized.as_ref().map_or_else(|| self.is_visible(p), |(shown, _)| *shown == p)
    }

    /// Resolve the press against the front layer even when the pointer just moved onto a panel
    pub(crate) fn panel_at(&self, ctx: &egui::Context, pos: egui::Pos2) -> Option<Panel> {
        self.hit(ctx, pos).map(|(panel, _)| panel)
    }

    pub(crate) fn graph_view_at(&self, ctx: &egui::Context, pos: egui::Pos2) -> Option<usize> {
        let (Panel::Graph, layer) = self.hit(ctx, pos)? else { return None };
        self.graph_views.iter().find(|(_, host, _)| *host == layer).map(|(id, _, _)| *id)
    }

    pub(crate) fn record_graph_view(&mut self, id: usize, ui: &Ui, detached: bool) {
        self.graph_views.push((id, ui.layer_id(), detached));
        if detached {
            let rect = ui.clip_rect().intersect(ui.available_rect_before_wrap());
            self.bodies.push((Panel::Graph, ui.ctx().viewport_id(), ui.layer_id(), rect));
            if ui.rect_contains_pointer(rect) {
                self.hovered = Some(Panel::Graph);
            }
        }
    }

    fn hit(&self, ctx: &egui::Context, pos: egui::Pos2) -> Option<(Panel, egui::LayerId)> {
        let viewport = ctx.viewport_id();
        let mut hits = self.bodies.iter().filter(|(_, window, _, rect)| *window == viewport && rect.contains(pos));
        let first = hits.next()?;
        let detached = |layer| self.graph_views.iter().any(|(_, host, floating)| *floating && *host == layer);
        let &(panel, _, layer, _) = if let Some(second) = hits.next() {
            // Canvases have their own child layers. Compare the hosting panels in paint order
            ctx.memory(|memory| {
                [first, second].into_iter().chain(hits).max_by_key(|(panel, _, layer, _)| {
                    let floating = detached(*layer) || self.workspace.layout().floating.iter().any(|window| window.column.panels().any(|p| p == panel));
                    (floating, memory.layer_ids().position(|id| id == *layer))
                })
            })?
        } else {
            first
        };

        (self.is_shown(panel) || detached(layer)).then_some((panel, layer))
    }

    #[cfg(test)]
    pub(crate) fn body_rect(&self, panel: Panel) -> Option<egui::Rect> {
        self.bodies.iter().find(|(shown, _, _, _)| *shown == panel).map(|(_, _, _, rect)| *rect)
    }

    /// Puts the default layout back. It replaces the workspace instead of editing it, which ends a drag in progress.
    pub fn reset(&mut self) {
        let mut next = Workspace::clone(&self.workspace);
        next.replace(default_workspace());
        self.workspace = Arc::new(next);
        if self.graph_detached {
            self.hide_graph();
        }
        self.maximized = None;
        self.raise = None;
        self.focus = None;
    }

    pub(crate) fn is_maximized(&self) -> bool {
        self.maximized.is_some()
    }

    pub(crate) fn toggle_maximized(&mut self) {
        if let Some((panel, _)) = self.maximized.take() {
            self.focus = Some(panel);
            return;
        }

        let panel = self.hovered.filter(|panel| self.is_visible(*panel)).unwrap_or(Panel::Graph);
        let mut layout = Workspace::clone(&self.workspace);
        layout.replace(Workspace::from_parts(Layout::new(Some(tabs(&[panel])), Vec::new()), Vec::new(), Vec::new()));
        self.maximized = Some((panel, Arc::new(layout)));
        self.focus = Some(panel);
    }

    /// Hide a visible panel, otherwise bring it up.
    pub fn toggle(&mut self, p: Panel) {
        self.maximized = None;
        if self.is_visible(p) { self.close(p) } else { self.focus(p) }
    }

    pub fn close(&mut self, p: Panel) {
        self.maximized = None;
        let mut next = Workspace::clone(&self.workspace);
        match next.set_visible(p, false, None, false, permissions) {
            Ok(()) => self.workspace = Arc::new(next),
            Err(error) => log::warn!("panel {p:?} was not closed: {error}"),
        }
    }

    /// Open `p` (where it was when closed, else where it lives by default), bring it to the
    /// front and give its group key focus on the next pass.
    pub fn focus(&mut self, p: Panel) {
        if self.reveal(p) {
            self.focus = Some(p);
        }
    }

    /// Show and raise a panel without transferring keyboard focus from the control that opened it.
    pub(crate) fn reveal(&mut self, p: Panel) -> bool {
        if p == Panel::Graph && self.graph_detached {
            return false;
        }
        if self.maximized.as_ref().is_some_and(|(shown, _)| *shown != p) {
            self.maximized = None;
        }
        let mut next = Workspace::clone(&self.workspace);
        match next.set_visible(p, true, None, false, permissions) {
            Ok(()) if validate(&next).is_ok() => {
                self.workspace = Arc::new(next);
                self.raise = Some(p);
                return true;
            }
            Ok(()) => log::warn!("panel {p:?} was not opened: it would break the graph's rules"),
            Err(error) => log::warn!("panel {p:?} was not opened: {error}"),
        }

        false
    }

    /// One change from the dock area. A change that is rejected, or that would break the graph's
    /// rules, leaves the layout as it was.
    fn apply(&mut self, action: Action<Panel>) {
        if self.maximized.is_some() {
            // Group ids belong to the temporary layout. Only a panel close also applies to the saved layout
            if let Action::Close { panel, .. } = action {
                self.close(panel);
            }
            return;
        }
        let mut next = Workspace::clone(&self.workspace);
        match next.apply(action, false, permissions) {
            Ok(_) if validate(&next).is_ok() => self.workspace = Arc::new(next),
            Ok(_) => log::warn!("a panel move would break the graph's rules"),
            Err(error) => log::warn!("a panel move was not applied: {error}"),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing

/// The tab text of `panel`: what it shows, where that has a name.
fn logical_label(app: &MaterialCraftApp, panel: Panel) -> String {
    match panel {
        Panel::Properties => crate::properties::title(app),
        Panel::Graph => {
            let id = crate::graph::view_tabs::docked_id(app);
            crate::graph::view_tabs::tabs(app)
                .into_iter()
                .find(|(tab, _, _)| Some(*tab) == id)
                .map_or_else(|| tr("Graph").to_owned(), |(_, label, _)| crate::graph::tabs::title(&label))
        }
        Panel::View3d => match crate::view3d::renderer_label(app) {
            Some(renderer) => format!("{} - {} - {}", crate::view3d::scene_label(app), tr(renderer), tr("3D View")),
            None => format!("{} - {}", crate::view3d::scene_label(app), tr("3D View")),
        },
        Panel::View2d => crate::view2d::title(app),
        p => tr(p.name()).to_string(),
    }
}

/// Draw the dock (graph and panels) into `ui`.
pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    title_controls::keyboard_navigation(ui.ctx());
    let labels = Panel::ALL.map(|panel| logical_label(app, panel));
    let inactive = Panel::ALL.map(|panel| app.ui.dock.workspace.layout().panel_state(&panel) == PanelState::Open);
    if app.ui.dock.specs.labels != labels || app.ui.dock.specs.inactive != inactive {
        app.ui.dock.specs.edit(|specs| {
            specs.labels = labels;
            specs.inactive = inactive;
        });
    }
    let config = DockConfig::default()
        .new_dock_zones(false)
        .title_bar_docks(false)
        .tab_close_buttons(true)
        // Mixed-case titles, as 0.4.1 set them; the caption face set them in capitals and clipped the long ones
        .tab_look(PanelTabLook::Underline)
        .column_cards(ColumnCards::All)
        // Screen captures through the control channel need floating panels inside the main window.
        .native_windows(app.control.is_none());
    // The area gets a clone of the layout and never writes it: every change goes through `Dock::apply`,
    // which holds the graph's rules. The specs leave `app` for the pass, as the bodies borrow it.
    let dock = &mut app.ui.dock;
    let shown = Arc::clone(dock.maximized.as_ref().map_or(&dock.workspace, |(_, layout)| layout));
    dock.hovered = None;
    dock.bodies.clear();
    dock.graph_views.clear();
    let (focus, raise) = (app.ui.dock.focus.take(), app.ui.dock.raise.take());
    let specs = std::mem::take(&mut app.ui.dock.specs);
    let docked_graphs = crate::graph::view_tabs::tabs(app)
        .into_iter()
        .filter(|(id, _, _)| !crate::graph::view_tabs::is_floating(app, *id))
        .map(|(id, label, _)| (id, label))
        .collect();
    let mut panels = Panels { app: &mut *app, docked_graphs, caption: None, grouped: Vec::new() };
    let mut area = DockArea::new(tr("Panels"), Bind::given(Arc::clone(&shown)), &specs, &mut panels, config);
    if let Some(panel) = focus {
        area = area.focus(panel);
    }
    if let Some(panel) = raise {
        area = area.raise(panel);
    }
    // Every body is hosted egui code (`host_body`), and the dock fills behind a hosted body with egui's panel fill. egui's
    // visuals are not the theme's, so the fill takes the theme's panel surface; otherwise it is egui's own dark grey in
    // every theme, under lists and pages that paint no background of their own.
    let panel = craft_ui::runtime::env::Env::of(ui).tokens.tokens().color(craft_theme::ColorToken::SurfacePanel);
    ui.visuals_mut().panel_fill = craft_ui::style::rgba_color(panel);
    let output = area.show(ui);
    panels.paint_group_titles(ui, &output.sources);
    panels.app.ui.dock.group_tabs = output.sources.into_iter().filter(|s| matches!(s.kind, SourceKind::Tab(_))).collect();
    app.ui.dock.specs = specs;
    if let Some(error) = &output.error {
        log::warn!("docking: {error:?}");
    }
    for action in output.actions {
        app.ui.dock.apply(action);
    }
    for action in output.requested {
        app.ui.dock.apply(action);
    }
    crate::graph::tabs::floating(app, ui);
}

/// The panels' bodies for the dock area.
struct Panels<'a> {
    app: &'a mut MaterialCraftApp,
    docked_graphs: Vec<(usize, String)>,
    caption: Option<(Panel, egui::Rect)>,
    grouped: Vec<(Panel, egui::LayerId, bool)>,
}

impl Panels<'_> {
    fn paint_group_titles(&self, ui: &Ui, tabs: &[DockSource<Panel>]) {
        for source in tabs {
            let SourceKind::Tab(panel) = source.kind else { continue };
            if source.viewport != ui.ctx().viewport_id() {
                continue;
            }
            let Some(&(_, layer, active)) = self.grouped.iter().find(|(p, _, _)| *p == panel) else { continue };
            let target = if panel == Panel::Properties { title_actions::Target::Properties } else { title_actions::Target::Panel(panel) };
            let focused = craft_ui::runtime::access::focused_node(ui.ctx()) == Some(source.id);
            title_controls::grouped_heading(ui, layer, target, &logical_label(self.app, panel), source.rect, active, focused);
        }
    }
}

impl DockPanels<Panel> for Panels<'_> {
    fn group_view(&mut self, panels: &[Panel], _active: usize, ui: &mut Ui, at: GroupAt, cx: &mut BodyCx<'_>) -> Option<f32> {
        self.caption = None;
        if panels != [Panel::Graph] || self.docked_graphs.len() < 2 {
            if let ([panel], GroupAt::Show(rect)) = (panels, at) {
                let h = craft_ui::runtime::env::Env::of(ui).tokens.size.panel_header;
                self.caption = Some((*panel, egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), (rect.top() + h).min(rect.bottom())))));
            }
            return None;
        }
        let GroupAt::Show(rect) = at else { return None };
        let id = crate::graph::view_tabs::docked_id(self.app)?;
        ui.painter().rect_filled(rect, 0.0, ui.visuals().panel_fill);
        crate::graph::tabs::strip(self.app, ui, &self.docked_graphs, id);
        // Use the entire remainder of the dock group, just as the dock does for a document body.
        let mut body = ui.new_child(egui::UiBuilder::new().id_salt("graph body").max_rect(ui.available_rect_before_wrap()));
        self.body(&Panel::Graph, &mut body, cx);
        Some(rect.height())
    }

    fn group_header(&mut self, panels: &[Panel], active: usize, ui: &mut Ui, _cx: &mut BodyCx<'_>) {
        if panels.len() == 1 {
            return;
        }
        self.grouped.extend(panels.iter().enumerate().map(|(index, &panel)| (panel, ui.layer_id(), index == active)));
        let Some(&panel) = panels.get(active) else { return };
        let target = match panel {
            Panel::Graph => {
                let Some(id) = crate::graph::view_tabs::docked_id(self.app) else { return };
                title_actions::Target::Graph(id)
            }
            Panel::Properties => title_actions::Target::Properties,
            _ => title_actions::Target::Panel(panel),
        };
        let title = logical_label(self.app, panel);
        let room = ui.max_rect();
        if let (Some(action), _) = title_controls::trailing(self.app, ui, target, &title, room) {
            title_actions::invoke(self.app, target, action);
        }
    }

    fn header_place(&self, _panels: &[Panel], _active: usize) -> HeaderPlace {
        HeaderPlace::end(0.65)
    }

    fn body(&mut self, panel: &Panel, ui: &mut Ui, _cx: &mut BodyCx<'_>) {
        if ui.ctx().viewport_id() != egui::ViewportId::ROOT {
            self.paint_group_titles(ui, &self.app.ui.dock.group_tabs);
        }
        let app = &mut *self.app;
        if let Some((caption, rect)) = self.caption.take()
            && caption == *panel
        {
            let target = match panel {
                Panel::Graph => crate::graph::view_tabs::docked_id(app).map(title_actions::Target::Graph),
                Panel::Properties => Some(title_actions::Target::Properties),
                _ => Some(title_actions::Target::Panel(*panel)),
            };
            if let Some(target) = target {
                let title = logical_label(app, *panel);
                let focus = craft_ui::runtime::access::focused_node(ui.ctx());
                let focused = app.ui.dock.group_tabs.iter().any(|source| matches!(source.kind, SourceKind::Tab(p) if p == *panel) && Some(source.id) == focus);
                title_controls::caption(app, ui, target, &title, rect, focused);
            }
        }
        app.ui.dock.bodies.push((*panel, ui.ctx().viewport_id(), ui.layer_id(), ui.clip_rect().intersect(ui.max_rect())));
        // The canvas has its own child layer. The host layer alone misses the pointer over it.
        if ui.rect_contains_pointer(ui.max_rect())
            || app.ui.dock.hovered.is_none() && ui.ctx().pointer_hover_pos().is_some_and(|pos| ui.clip_rect().contains(pos) && ui.max_rect().contains(pos))
        {
            app.ui.dock.hovered = Some(*panel);
        }
        match panel {
            Panel::Graph => {
                if let Some(id) = crate::graph::view_tabs::docked_id(app) {
                    crate::graph::tabs::canvas(app, ui, id);
                }
            }
            Panel::View3d => crate::view3d::show(app, ui),
            Panel::View2d => crate::view2d::show(app, ui),
            Panel::Explorer => crate::explorer::show(app, ui),
            Panel::Library => crate::library::show(app, ui),
            Panel::Properties => crate::properties::show(app, ui),
            Panel::Console => crate::windows::console(app, ui),
            Panel::History => crate::windows::history(app, ui),
        }
    }

    fn footer(&mut self, panel: &Panel, ui: &mut Ui, _cx: &mut BodyCx<'_>) {
        if *panel == Panel::History {
            crate::windows::history_footer(self.app, ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_workspace_has_every_panel_and_is_valid() {
        let w = default_workspace();
        assert!(validate(&w).is_ok());
        for panel in Panel::ALL {
            assert!(w.layout().contains(&panel) || w.hidden().iter().any(|(p, _)| *p == panel), "{panel:?} is neither shown nor hidden");
        }
    }

    #[test]
    fn a_floating_view_gets_the_press_over_the_graph_even_before_hover_updates() {
        use crate::gesture::{Button, Pointer};
        let mut app = crate::MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        // The 2D viewport has no bounds until an image is ready
        let graph = app.session.graph_mut().unwrap();
        graph.size = [5; 2];
        app.session.view2d.node = Some(graph.add_node("uniform", [0.0; 2]));
        app.session.cook();
        app.control = Some(craft_automation::ControlChannel::new(std::sync::mpsc::channel().1));
        app.ui.dock.apply(Action::float(Panel::View2d, egui::Rect::from_min_size(egui::pos2(440.0, 120.0), vec2(400.0, 290.0))));
        app.ui.prefs.pointer_shortcuts.insert("node.add.node:blur".into(), vec![Pointer::plain(Button::Middle)]);
        let mut h = egui_kittest::Harness::builder().with_size(vec2(1600.0, 960.0)).build_eframe(|cc| {
            crate::MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
            app
        });
        h.run_steps(5);
        let overlap = h.state().graph.view.intersect(h.state().view2d.viewport);
        assert!(overlap.is_positive());
        let pos = overlap.center();
        assert_eq!(h.state().ui.dock.panel_at(&h.ctx, pos), Some(Panel::View2d));
        let count = h.state().session.graph().unwrap().nodes.len();
        h.input_mut().events.push(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Middle, pressed, modifiers: egui::Modifiers::NONE });
            h.run_steps(2);
        }
        assert_eq!(h.state().session.graph().unwrap().nodes.len(), count);
    }

    /// A panel a command shows comes in front of the floating windows on the next pass, and only then.
    #[test]
    fn a_focused_panel_is_raised_for_one_frame() {
        let mut app = crate::MaterialCraftApp::headless(materialcraft_engine::sample_session(), crate::UiState::default());
        app.ui.dock.focus(Panel::Properties);
        assert_eq!(app.ui.dock.raise, Some(Panel::Properties));

        let mut harness = egui_kittest::Harness::builder().with_size(egui::vec2(1600.0, 960.0)).build_eframe(|cc| {
            crate::MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
            app
        });
        harness.run_steps(2);

        assert_eq!(harness.state().ui.dock.raise, None);
    }

    /// A reset ends a tab drag in progress: it replaces the workspace, which moves its generation; edits keep it.
    #[test]
    fn only_a_reset_replaces_the_workspace() {
        let mut dock = Dock::default();
        let start = dock.workspace().generation();
        dock.focus(Panel::Console);
        dock.close(Panel::Library);
        assert_eq!(dock.workspace().generation(), start);
        dock.reset();
        assert_ne!(dock.workspace().generation(), start);
        assert_eq!(dock, Dock::default());
    }

    #[test]
    fn the_graph_stays_put_and_panels_come_back() {
        let mut dock = Dock::default();
        dock.close(Panel::Graph);
        assert!(dock.is_open(Panel::Graph));
        let before = dock.clone();
        for p in [Panel::Properties, Panel::Library, Panel::View3d] {
            dock.close(p);
            assert!(!dock.is_open(p));
            dock.focus(p);
            assert!(dock.is_visible(p), "{p:?}");
            assert_eq!(dock, before, "{p:?} came back elsewhere");
        }
        dock.focus(Panel::Console);
        assert!(dock.is_visible(Panel::Console));
        assert_eq!(serde_json::from_value::<Dock>(serde_json::json!([1, 2])).unwrap(), Dock::default());
    }
}
