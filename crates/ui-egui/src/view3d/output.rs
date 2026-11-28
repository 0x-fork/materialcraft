//! What leaves the 3D view: the rendered frame as a file or on the clipboard, the shown mesh as
//! an OBJ file, and the view's state as a file to load again later

use crate::MaterialCraftApp;
use crate::i18n::tr;

/// Put the shown frame on the clipboard
pub(super) fn copy_render(app: &mut MaterialCraftApp, context: &egui::Context) {
    let Some((width, height, pixels)) = &app.view3d.shown else { return };

    context.copy_image(egui::ColorImage::from_rgba_unmultiplied([*width as usize, *height as usize], pixels));
    app.toast(tr("Render copied to the clipboard"), false);
}

/// Ask where to save the shown frame as a PNG file
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn save_render(app: &mut MaterialCraftApp) {
    let Some(frame) = app.view3d.shown.clone() else { return };

    let name = format!("{}.png", materialcraft_engine::formats::safe_file_name(&super::frame::shown_label(app)));
    let dialog = craft_dialogs::FileDialog::save().file_name(name).filter("PNG", &["png"]);
    crate::native_dialogs::ask(app, dialog, crate::native_dialogs::Then::SaveRender(Box::new(frame)));
}

/// The browser has no file dialog for a render: the frame goes to the clipboard instead
#[cfg(target_arch = "wasm32")]
pub(super) fn save_render(app: &mut MaterialCraftApp) {
    app.toast(tr("Saving a render needs the desktop app; copy it to the clipboard instead"), true);
}

/// Ask where to save the mesh the view shows, raised by the height output when it is, as an OBJ file
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn export_geometry(app: &mut MaterialCraftApp) {
    let Some(mesh) = displayed_mesh(app) else {
        app.toast(tr("The 3D view has not drawn a mesh yet"), true);
        return;
    };
    let name = format!("{}.obj", materialcraft_engine::formats::safe_file_name(&super::frame::shown_label(app)));
    let dialog = craft_dialogs::FileDialog::save().file_name(name).filter("Wavefront OBJ", &["obj"]);
    crate::native_dialogs::ask(app, dialog, crate::native_dialogs::Then::ExportGeometry(mesh));
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn displayed_mesh(app: &MaterialCraftApp) -> Option<std::sync::Arc<materialcraft_engine::geom::Mesh>> {
    app.view3d.shown_scene.as_ref().map(|frame| frame.scene.mesh.clone())
}

/// Ask where to save the view's state
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn save_state(app: &mut MaterialCraftApp) {
    let extension = materialcraft_engine::VIEW_STATE_EXTENSION;
    let dialog = craft_dialogs::FileDialog::save().file_name(format!("3d-view.{extension}")).filter(tr("3D view state"), &[extension]);
    crate::native_dialogs::ask(app, dialog, crate::native_dialogs::Then::SaveViewState);
}

/// Ask for a saved state to apply; `with_mesh` also switches to the mesh it was saved with
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn load_state(app: &mut MaterialCraftApp, with_mesh: bool) {
    let dialog = craft_dialogs::FileDialog::open().filter(tr("3D view state"), &[materialcraft_engine::VIEW_STATE_EXTENSION]);
    crate::native_dialogs::ask(app, dialog, crate::native_dialogs::Then::LoadViewState { with_mesh });
}

/// Ask where to save the shown frame as a PNG, EXR or TGA image: the frame's display pixels as a
/// linear color image (what Save image writes)
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn save_image(app: &mut MaterialCraftApp) {
    let Some((w, h, px)) = app.view3d.shown.clone() else { return };
    let name = materialcraft_engine::formats::safe_file_name(&app.session.pkg.name);
    let dialog =
        craft_dialogs::FileDialog::save().file_name(format!("{name}-3d.png")).filter("PNG", &["png"]).filter("OpenEXR", &["exr"]).filter("TGA", &["tga"]);
    crate::native_dialogs::ask(app, dialog, crate::native_dialogs::Then::SaveImage(Box::new(frame_image(w, h, &px))));
}

/// The frame's display pixels as a linear color image (what Save image writes).
#[cfg(any(not(target_arch = "wasm32"), test))]
pub(crate) fn frame_image(w: u32, h: u32, px: &[u8]) -> materialcraft_engine::image::Image {
    use materialcraft_engine::image::{Image, Kind, srgb_to_linear};
    Image::generate(w, h, Kind::Color, |x, y| {
        let i = (y as usize * w as usize + x as usize) * 4;
        let channel = |offset: usize| px.get(i + offset).map_or(0, |value| *value);
        [
            srgb_to_linear(f32::from(channel(0)) / 255.0),
            srgb_to_linear(f32::from(channel(1)) / 255.0),
            srgb_to_linear(f32::from(channel(2)) / 255.0),
            f32::from(channel(3)) / 255.0,
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_frame_is_a_linear_color_image() {
        let px = [255u8, 0, 0, 255, 0, 128, 0, 128];
        let image = frame_image(2, 1, &px);
        assert_eq!((image.width(), image.height()), (2, 1));
        assert!(!image.is_gray());
        let red = image.get(0, 0, false);
        assert!((red[0] - 1.0).abs() < 1e-6 && red[1] == 0.0 && (red[3] - 1.0).abs() < 1e-6, "{red:?}");
        let green = image.get(1, 0, false);
        assert!(green[0] == 0.0 && (green[1] - 0.215_86).abs() < 1e-3 && (green[3] - 128.0 / 255.0).abs() < 1e-6, "{green:?}");
        assert_eq!(frame_image(2, 2, &[]).get(0, 0, false), [0.0, 0.0, 0.0, 0.0], "short input stays safe");
    }
}
