use crate::MaterialCraftApp;
use materialcraft_engine::{GraphTab, GraphTarget, MaterialPreview, MaterialSource, Session, core::MaterialChannel, eval::NodeOutput};
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
};

/// The panel owns its channel bindings and retains their last images while another package is active.
pub(super) struct PinnedMaterial {
    document: u64,
    graphs: Vec<GraphTab>,
    preview: MaterialPreview,
    sources: BTreeMap<MaterialChannel, MaterialSource>,
    images: BTreeMap<MaterialChannel, (u64, NodeOutput)>,
}

impl PinnedMaterial {
    pub(super) fn update(&mut self, session: &Session) {
        if session.document_id != self.document {
            return;
        }

        for (channel, source) in &self.sources {
            if let Some(output) = session.material_output(source).filter(|output| output.image_info().is_some()) {
                let key = session.material_source_key(source);
                if self.images.get(channel).is_none_or(|(old, _)| *old != key) {
                    self.images.insert(*channel, (key, output.clone()));
                }
            }
        }
    }
}

pub(super) fn outputs<'a>(pin: &'a Option<PinnedMaterial>, session: &'a Session) -> Vec<(&'static str, &'a NodeOutput)> {
    match pin {
        Some(pin) => pin.images.iter().map(|(channel, (_, output))| (channel.id(), output)).collect(),
        None => session.material_outputs(),
    }
}

pub(super) fn rendered_view(app: &MaterialCraftApp) -> materialcraft_engine::View3d {
    if let Some(pin) = &app.view3d.pinned
        && let Ok(package) = app.session.package(pin.document)
    {
        return app.session.rendered_view3d_for(&pin.preview, package);
    }

    app.session.rendered_view3d()
}

pub(super) fn key(app: &MaterialCraftApp) -> (u64, u64) {
    let Some(pin) = &app.view3d.pinned else { return (app.session.document_id, app.session.material_key()) };
    let mut hash = DefaultHasher::new();
    for (channel, (key, _)) in &pin.images {
        (channel, key).hash(&mut hash);
    }
    (pin.document, hash.finish())
}

pub(super) fn height_key(app: &MaterialCraftApp) -> Option<u64> {
    match &app.view3d.pinned {
        Some(pin) => pin.images.get(&MaterialChannel::Height).map(|(key, _)| *key),
        None => app.session.material_channel_key(MaterialChannel::Height),
    }
}

pub(crate) fn is_pinned(app: &MaterialCraftApp) -> bool {
    app.view3d.pinned.is_some()
}

pub(crate) fn toggle_pin(app: &mut MaterialCraftApp) -> bool {
    if app.view3d.pinned.take().is_some() {
        crate::cook::release_unused_previews(app);
        return false;
    }

    let session = &app.session;
    let document = session.document_id;
    let preview = session.material_preview.clone();
    let graphs = preview.graphs().into_iter().filter_map(|graph| GraphTab::new(GraphTarget { document, graph }, &session.pkg)).collect();
    let sources = preview.sources(&session.pkg);
    let mut pin = PinnedMaterial { document, graphs, preview, sources, images: BTreeMap::new() };
    pin.update(session);
    app.view3d.pinned = Some(pin);
    true
}

pub(crate) fn refresh_pin(app: &mut MaterialCraftApp, command: &str) {
    let Some(mut pin) = app.view3d.pinned.take() else { return };

    // A replacement can reuse the channel bindings while supplying different pixels
    if command == "file.reload" && pin.document == app.session.document_id {
        return;
    }

    let Ok(package) = app.session.package(pin.document) else { return };
    let mut remap = BTreeMap::new();
    let had_graph = !pin.graphs.is_empty();
    pin.graphs.retain_mut(|tab| {
        let was = tab.target.graph;
        let Some(new) = tab.clone().follow(package) else { return false };
        remap.insert(was, new.target.graph);
        *tab = new;
        true
    });
    if had_graph && pin.graphs.is_empty() {
        return;
    }

    pin.preview.graph = pin.preview.graph.and_then(|index| remap.get(&index).copied());
    let rebase = |_: &MaterialChannel, source: &mut MaterialSource| {
        let Some(graph) = remap.get(&source.graph) else { return false };
        source.graph = *graph;
        true
    };
    pin.preview.channels.retain(rebase);
    pin.sources.retain(rebase);
    let live = pin.preview.sources(package);
    pin.images.retain(|channel, _| live.get(channel).is_some_and(|source| pin.sources.get(channel) == Some(source)));
    pin.sources = live;
    app.view3d.pinned = Some(pin);
}

pub(crate) fn cook_graphs(app: &MaterialCraftApp) -> std::collections::BTreeSet<usize> {
    let mut graphs = app.session.material_preview.graphs();
    if let Some(pin) = &app.view3d.pinned
        && pin.document == app.session.document_id
    {
        graphs.extend(pin.preview.graphs());
    }
    graphs
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn reloading_the_pinned_graph_does_not_display_its_previous_material() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("replacement.mcraft");
        let mut replacement = materialcraft_engine::sample_session();
        replacement.graph_mut().unwrap().size = [5; 2];
        materialcraft_engine::commands::execute_request(&mut replacement, "file.saveAs", &json!({"path": path})).unwrap();

        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().size = [4; 2];
        app.session.path = Some(path.display().to_string());
        app.session.cook();

        assert!(toggle_pin(&mut app));
        assert!(!outputs(&app.view3d.pinned, &app.session).is_empty());

        app.run("file.reload", json!({})).unwrap();

        assert_eq!(app.session.graph().unwrap().size, [5; 2]);
        assert!(outputs(&app.view3d.pinned, &app.session).is_empty());
        assert!(!is_pinned(&app));
    }

    #[test]
    fn pinned_3d_material_keeps_its_cooked_channels_while_another_graph_is_open() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().size = [4; 2];
        app.session.cook();

        assert!(toggle_pin(&mut app));
        let original = key(&app);
        let channels: Vec<_> = outputs(&app.view3d.pinned, &app.session).into_iter().map(|(kind, _)| kind).collect();
        assert!(!channels.is_empty());
        app.run("file.new", json!({"name":"Other","template":"empty"})).unwrap();
        app.session.cook();

        assert!(app.session.material_outputs().is_empty());
        assert_eq!(key(&app), original);
        assert_eq!(outputs(&app.view3d.pinned, &app.session).into_iter().map(|(kind, _)| kind).collect::<Vec<_>>(), channels);
        assert!(!toggle_pin(&mut app));
        assert!(outputs(&app.view3d.pinned, &app.session).is_empty());
    }
}
