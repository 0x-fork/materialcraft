//! The graph tabs: the graphs the graph editor holds open, across every open package, in the order their tabs show.
//! The active tab is not stored: it is the session's open graph (`document_id`, `graph`). Opening a graph by any
//! route gives it a tab; closing a tab leaves its package open.

use serde_json::{Value, json};

use crate::commands::{CommandSpec, bad};
use crate::{GraphTarget, Result, Session, cmd};
use materialcraft_core::Package;

/// One tab: the graph it shows, with what the graph looked like when the tabs were last brought up to date, so a tab
/// follows its graph when graphs before it are removed, restored by undo, or renamed.
#[derive(Clone, Debug)]
struct Tab {
    target: GraphTarget,
    path: String,
    graphs: usize,
}

impl Tab {
    fn new(target: GraphTarget, package: &Package) -> Option<Self> {
        let path = package.graphs.get(target.graph)?.sbs_path();
        Some(Tab { target, path, graphs: package.graphs.len() })
    }

    /// The tab after its package changed: at the graph of its path, else, while the package holds as many graphs as
    /// before, at its index under the graph's new name; `None` once its graph is gone.
    fn follow(mut self, package: &Package) -> Option<Self> {
        let count = package.graphs.len();
        let same = |index: usize| package.graphs.get(index).is_some_and(|graph| graph.sbs_path() == self.path);
        if !same(self.target.graph) {
            match package.graphs.iter().position(|graph| graph.sbs_path() == self.path) {
                Some(index) => self.target.graph = index,
                None if count == self.graphs && self.target.graph < count => self.path = package.graphs[self.target.graph].sbs_path(),
                None => return None,
            }
        }
        self.graphs = count;
        Some(self)
    }
}

/// The graph tabs and the graph the session showed when they were last brought up to date.
#[derive(Clone, Debug, Default)]
pub(crate) struct GraphTabs {
    tabs: Vec<Tab>,
    /// The open graph at the last update and its path: a different graph since then was opened and gets a tab.
    shown: Option<(GraphTarget, String)>,
}

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "graph.tab.close",
            "Close graph tab",
            [],
            Some("Ctrl+W"),
            "{document?, graph?} closes a graph's tab (default: the open graph's) and leaves its package open; closing the open graph's tab opens the tab beside it",
            has_tabs,
            close
        ),
        cmd!("graph.tab.next", "Next graph tab", [], Some("Ctrl+PageDown"), "{} opens the graph of the next tab", has_other_tabs, |session, _| step(
            session, 1
        )),
        cmd!("graph.tab.previous", "Previous graph tab", [], Some("Ctrl+PageUp"), "{} opens the graph of the previous tab", has_other_tabs, |session, _| {
            step(session, -1)
        }),
    ]
}

fn has_tabs(session: &Session) -> std::result::Result<(), String> {
    if session.graph_tabs.tabs.is_empty() { Err("no graph tab is open".into()) } else { Ok(()) }
}

fn has_other_tabs(session: &Session) -> std::result::Result<(), String> {
    if session.graph_tabs.tabs.len() < 2 { Err("no other graph tab is open".into()) } else { Ok(()) }
}

fn close(session: &mut Session, parameters: &Value) -> Result<Value> {
    session.sync_graph_tabs();
    let target = GraphTarget::resolve(session, parameters)?;
    let at = session.graph_tabs.tabs.iter().position(|tab| tab.target == target).ok_or_else(|| bad("graph.tab.close", "no tab shows that graph"))?;
    session.graph_tabs.tabs.remove(at);
    if session.active_graph() == Some(target)
        && let Some(next) = session.graph_tabs.tabs.get(at).or_else(|| session.graph_tabs.tabs.last()).map(|tab| tab.target)
    {
        session.show_graph(next)?;
    }
    session.graph_tabs.shown = session.shown_graph();
    Ok(json!({"tabs": session.graph_tabs.tabs.len()}))
}

fn step(session: &mut Session, by: isize) -> Result<Value> {
    session.sync_graph_tabs();
    let tabs = &session.graph_tabs.tabs;
    let count = tabs.len() as isize;
    let next = match session.active_graph().and_then(|active| tabs.iter().position(|tab| tab.target == active)) {
        Some(at) => (at as isize + by).rem_euclid(count),
        None if by < 0 => count - 1,
        None => 0,
    };
    let target = tabs.get(next as usize).map(|tab| tab.target).ok_or_else(|| bad("graph.tab.next", "no graph tab is open"))?;
    session.show_graph(target)?;
    session.sync_graph_tabs();
    Ok(json!({"document": target.document, "graph": target.graph}))
}

impl Session {
    /// The open graph, when a package with that graph is open.
    pub(crate) fn active_graph(&self) -> Option<GraphTarget> {
        (self.document_open && self.graph().is_ok()).then(|| GraphTarget::active(self))
    }

    fn shown_graph(&self) -> Option<(GraphTarget, String)> {
        let target = self.active_graph()?;
        Some((target, self.graph().ok()?.sbs_path()))
    }

    /// The graphs the tabs show, in their order. The open graph's tab is the active one; it has none after its tab was
    /// closed.
    pub fn graph_tabs(&self) -> Vec<GraphTarget> {
        self.graph_tabs.tabs.iter().map(|tab| tab.target).collect()
    }

    /// Opens `target`'s package, then the graph, as `graph.open` does.
    pub(crate) fn show_graph(&mut self, target: GraphTarget) -> Result<()> {
        if !self.document_open || target.document != self.document_id {
            self.switch_document(target.document)?;
        }
        self.package(target.document)?.graph(target.graph)?;
        self.open_graph_index(target.graph);
        Ok(())
    }

    /// Opens graph `index` of the active package: the editor shows it with nothing selected.
    pub(crate) fn open_graph_index(&mut self, index: usize) {
        self.graph = index;
        self.open_material_preview();
        self.selection.clear();
        self.annotation_selection = None;
        self.view2d.node = None;
        self.dirty = true;
    }

    /// Gives the open graph a tab when it has none.
    pub(crate) fn add_graph_tab(&mut self) {
        if let Some(active) = self.active_graph()
            && !self.graph_tabs.tabs.iter().any(|tab| tab.target == active)
            && let Some(tab) = Tab::new(active, &self.pkg)
        {
            self.graph_tabs.tabs.push(tab);
        }
        self.graph_tabs.shown = self.shown_graph();
    }

    /// Brings the tabs up to date after the packages changed: a tab follows its graph, closes with its graph or
    /// package, and a graph opened since the last update gets a tab. When the open graph's tab closed with its graph or
    /// package, the tab beside it opens instead of whatever graph the session fell back to.
    pub(crate) fn sync_graph_tabs(&mut self) {
        let shown = self.graph_tabs.shown.clone();
        let shown_at = shown.as_ref().and_then(|(target, _)| self.graph_tabs.tabs.iter().position(|tab| tab.target == *target));
        let mut kept: Vec<Tab> = Vec::with_capacity(self.graph_tabs.tabs.len());
        let mut shown_closed = false;
        for (at, tab) in std::mem::take(&mut self.graph_tabs.tabs).into_iter().enumerate() {
            match self.package(tab.target.document).ok().and_then(|package| tab.follow(package)) {
                Some(tab) if !kept.iter().any(|other| other.target == tab.target) => kept.push(tab),
                Some(_) => {}
                None => shown_closed |= shown_at == Some(at),
            }
        }
        self.graph_tabs.tabs = kept;

        let now = self.shown_graph();
        let Some((active, _)) = now.clone() else {
            self.graph_tabs.shown = None;
            return;
        };
        if now == shown || self.graph_tabs.tabs.iter().any(|tab| tab.target == active) {
            self.graph_tabs.shown = now;
            return;
        }
        if shown_closed && let Some(at) = shown_at {
            let tabs = &self.graph_tabs.tabs;
            if let Some(next) = tabs.get(at).or_else(|| tabs.last()).map(|tab| tab.target)
                && self.show_graph(next).is_ok()
            {
                self.graph_tabs.shown = self.shown_graph();
                return;
            }
        }
        self.add_graph_tab();
    }

    /// The graph tabs as `session.inspect` lists them.
    pub(crate) fn inspect_graph_tabs(&self) -> Value {
        let active = self.active_graph();
        json!(
            self.graph_tabs
                .tabs
                .iter()
                .filter_map(|tab| {
                    let package = self.package(tab.target.document).ok()?;
                    let graph = package.graphs.get(tab.target.graph)?;
                    let modified = self.open_packages().into_iter().find(|entry| entry.0 == tab.target.document).is_some_and(|entry| entry.3);
                    Some(json!({
                        "document": tab.target.document, "graph": tab.target.graph, "name": graph.display_name(), "path": graph.sbs_path(),
                        "active": active == Some(tab.target), "modified": modified,
                    }))
                })
                .collect::<Vec<_>>()
        )
    }
}

#[cfg(test)]
#[path = "graph_tabs.test.rs"]
mod tests;
