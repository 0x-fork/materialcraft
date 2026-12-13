//! The graph tabs above the graph toolbar: one per graph the editor holds open, across the open packages. Selecting a
//! tab opens its graph and closing one closes its tab, both through the engine's commands (`graph.open`,
//! `graph.tab.close`), so automation reaches the same tabs.

use crate::MaterialCraftApp;
use crate::i18n::tr;
use craft_ui::contract::Show as _;
use craft_ui::display::{Shade, Text};
use craft_ui::tabs::{DocumentTab, DocumentTabs, DocumentTabsEvent};
use materialcraft_engine::GraphTarget;
use serde_json::json;

/// The strip's automation key; a tab is `graph.tabs.<place>`.
pub(crate) const KEY: &str = "graph.tabs";

/// Shows the tabs; false when the open graph's tab was closed, and the editor shows no graph.
pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut egui::Ui) -> bool {
    let tabs = tabs(app);
    let active = (app.session.has_package() && app.session.graph().is_ok()).then(|| GraphTarget::active(&app.session));
    let mut strip = DocumentTabs::new(tr("Graph tabs"), &tabs).automation_key(KEY);
    if let Some(active) = active.filter(|active| tabs.iter().any(|tab| tab.id == *active)) {
        strip = strip.selected(active);
    }
    let events = strip.show(ui).events;
    for event in events {
        match event {
            DocumentTabsEvent::Selected(target) | DocumentTabsEvent::Activated(target) | DocumentTabsEvent::Picked(target) if Some(target) != active => {
                app.run("graph.open", json!({"document": target.document, "graph": target.graph}));
            }
            DocumentTabsEvent::CloseRequested(target) => {
                app.run("graph.tab.close", json!({"document": target.document, "graph": target.graph}));
            }
            _ => {}
        }
    }

    if tabs.is_empty() && active.is_some() {
        Text::new(tr("No graph is open. Open a graph from the Explorer.")).shade(Shade::Muted).show(ui);
        return false;
    }
    true
}

/// A tab per graph the session holds open: the graph's name, with the modified mark while its package has unsaved
/// changes, and the package in its hover text, since graphs of two packages can share a name.
fn tabs(app: &MaterialCraftApp) -> Vec<DocumentTab<GraphTarget>> {
    let session = &app.session;
    let packages = session.open_packages();
    session
        .graph_tabs()
        .into_iter()
        .filter_map(|target| {
            let (_, package, _, modified) = packages.iter().find(|entry| entry.0 == target.document)?;
            let graph = package.graphs.get(target.graph)?;
            let tooltip = format!("{} ({})", graph.sbs_path(), package.name);
            Some(
                DocumentTab::new(target, graph.display_name().to_string())
                    .modified(*modified)
                    .tooltip(tooltip)
                    .list_key(format!("{}.{}", target.document, target.graph)),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{MaterialCraftApp, UiState};
    use egui_kittest::kittest::{By, Queryable as _};
    use serde_json::json;

    #[test]
    fn a_tab_click_opens_its_graph_and_its_close_button_opens_the_neighbour() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.run("graph.rename", json!({"name": "Alpha"})).unwrap();
        for name in ["Beta", "Gamma"] {
            app.run("graph.duplicate", json!({"graph": 0})).unwrap();
            app.run("graph.rename", json!({"name": name})).unwrap();
        }
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(700.0, 80.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                |ui, app: &mut MaterialCraftApp| {
                    let _ = super::show(app, ui);
                },
                app,
            );
        harness.run();
        let open = |harness: &egui_kittest::Harness<'_, MaterialCraftApp>| harness.state().session.graph().unwrap().name.clone();

        harness.get(By::new().role(egui::accesskit::Role::Tab).label_contains("Beta")).click();
        harness.run();
        assert_eq!(open(&harness), "Beta");

        harness.get(By::new().role(egui::accesskit::Role::Button).label_contains("Close Beta")).click();
        harness.run();
        assert_eq!(open(&harness), "Gamma", "closing the open graph's tab opens the tab after it");
        assert_eq!(harness.state().session.graph_tabs().len(), 2);
    }
}
