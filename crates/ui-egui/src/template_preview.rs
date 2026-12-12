use craft_host::queue::Cancel;
use craft_ui::primitives::{LoadFailure, LoadedPicture, Revision, ThumbRender, ThumbRequest, ThumbSource};
use craft_ui::shell::ThumbKey;
use egui::ColorImage;
use materialcraft_engine::core::Graph;

#[cfg(not(target_arch = "wasm32"))]
use super::{preview_cache_settings::PreviewCacheSettings, preview_disk_cache::PreviewDiskCache};

/// The one source of template pictures, for Home and the New graph dialog alike; the function template is blank.
#[derive(Clone)]
pub(crate) struct TemplateSource {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) persistence: Option<PreviewCacheSettings>,
}

impl ThumbSource<ThumbKey> for TemplateSource {
    // Templates are built into the app, so their pictures never change within a run
    fn revision(&self, _key: &ThumbKey, _request: &ThumbRequest) -> Revision {
        Revision::new(0)
    }

    fn render(&self, key: &ThumbKey, request: &ThumbRequest) -> ThumbRender {
        match key {
            ThumbKey::Template(id) if id != crate::template_card::FUNCTION_TEMPLATE => {
                let (id, side) = (id.clone(), request.side);
                let source = self.clone();
                ThumbRender::Later(Box::new(move |cancel| source.picture(&id, side, cancel)))
            }
            _ => ThumbRender::Blank,
        }
    }
}

impl TemplateSource {
    fn picture(&self, id: &str, side: u32, cancel: &Cancel) -> Result<LoadedPicture, LoadFailure> {
        if cancel.is_cancelled() {
            return Err(LoadFailure::Missing);
        }

        let graph = materialcraft_engine::samples::template(id, "t", 8).map_err(|_| LoadFailure::Missing)?;
        #[cfg(not(target_arch = "wasm32"))]
        let rgba = {
            let disk = self.persistence.clone().and_then(PreviewDiskCache::configured);
            template_pixels(disk, graph, side, cancel, |graph| render_template(graph, side, cancel))
        };
        #[cfg(target_arch = "wasm32")]
        let rgba = render_template(graph, side, cancel);
        let rgba = rgba.ok_or(LoadFailure::Missing)?;
        Ok(LoadedPicture::Image(ColorImage::from_rgba_unmultiplied([side as usize; 2], &rgba)))
    }
}

// These built-in graphs are self-contained. Keep their studio renders separate from flat library tiles.
#[cfg(not(target_arch = "wasm32"))]
fn template_pixels(disk: Option<PreviewDiskCache>, graph: Graph, side: u32, cancel: &Cancel, render: impl FnOnce(Graph) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    use sha2::{Digest, Sha256};

    if let Some(disk) = disk.filter(PreviewDiskCache::enabled) {
        let mut hash = Sha256::new();
        hash.update(b"materialcraft-template-studio-sphere-v1");
        if materialcraft_engine::eval::write_graph_cook_content(&graph, &mut hash).is_ok() {
            return disk.get_or_render(hash.finalize().into(), side, cancel, || render(graph));
        }
    }

    render(graph)
}

/// Cook the template and render it on the studio sphere only on a cache miss.
fn render_template(graph: Graph, side: u32, cancel: &Cancel) -> Option<Vec<u8>> {
    let light = materialcraft_render::Lighting::new("studio");
    let scene = materialcraft_render::Scene::builtin("sphere");
    let settings = materialcraft_render::Settings { distance: 2.7, supersample: 2, ..Default::default() };
    let mut session = materialcraft_engine::Session::new(materialcraft_engine::core::Package::new("t"));
    session.pkg.graphs.push(graph);
    session.material_preview = materialcraft_engine::MaterialPreview::for_graph(&session.pkg, 0);
    session.cook();
    let maps = materialcraft_render::Maps::from_usages(session.material_maps());
    materialcraft_render::render_cancellable(&scene, &maps, &light, &settings, side, side, cancel.flag())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "template_preview.test.rs"]
mod tests;
