//! The toolbar above the image: what is shown, where it goes, and which panels are open

use std::sync::Arc;

use craft_behavior::IconId;
use craft_theme::Variant;
use craft_ui::bars::{Bar, BarKind};
use craft_ui::buttons::{ActiveLook, IconButton, PopupMark, ToggleButton};
use craft_ui::contract::{Bind, PadEdges, PopupKind, Props as _, Show as _, ShowContainer as _, Trigger};
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::primitives::IconSpec;
use craft_ui::runtime::commands::{ClipItem, ClipboardHandle};
use craft_ui::style::GlyphRole;
use craft_ui::value_drag::Slider;
use egui::Ui;
use serde_json::json;

use super::output_choice::OutputChoice;
use super::shown::Shown;
use crate::MaterialCraftApp;
use crate::i18n::tr;

/// What a control of the bar asked for this pass, applied after the bar: the bar's body and its trailing group are
/// two closures, so neither holds the app.
enum Act {
    /// Run `view.2d` with these parameters.
    View(serde_json::Value),
    /// Choose a background image file.
    #[cfg(not(target_arch = "wasm32"))]
    Background,
    /// Save the shown image to a file.
    #[cfg(not(target_arch = "wasm32"))]
    Save,
    /// Put the shown image on the clipboard.
    Copy,
}

fn icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(IconId::new(name))
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, shown: Option<&Shown>) {
    let view = app.session.view2d.clone();
    let full_image = shown.is_some_and(|image| image.refining_to.is_none());
    let choices = shown.map(|shown| OutputChoice::all(app, shown)).unwrap_or_default();
    // An output node's menu lists the graph's outputs, even one; another node has something to choose only with several ports
    let outputs = shown.is_some_and(|shown| OutputChoice::shows_output(app, shown));
    let mut acts = Vec::new();

    Bar::new(tr("2D view tools"), BarKind::Tool).pad_edges(PadEdges::Inline).show(ui, |ui, _| {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let name = tr("Background Image");
            if IconButton::new(icon("background-image"))
                .label(name)
                .tooltip(name)
                .selected(view.background.is_some())
                .glyphs(GlyphRole::ToolRail)
                .show(ui)
                .clicked()
            {
                acts.push(Act::Background);
            }
            let save = tr("Save Image...");
            if IconButton::new(icon("floppy-disk-fill")).label(save).tooltip(save).enabled(full_image).glyphs(GlyphRole::ToolRail).show(ui).clicked() {
                acts.push(Act::Save);
            }
        }
        let copy = tr("Copy Image to Clipboard");
        if IconButton::new(icon("copy-fill")).label(copy).tooltip(copy).enabled(full_image).glyphs(GlyphRole::ToolRail).show(ui).clicked() {
            acts.push(Act::Copy);
        }
        if let Some(parameters) = output_menu(ui, &choices, outputs) {
            acts.push(Act::View(parameters));
        }

        // Greyed until the 3D view's Scene menu turns Display UVs in 2D View on; then it shows the mesh's UVs and a
        // press turns them off again. Plain text, framed only while on
        let mut uv = view.uv;
        ToggleButton::new("UV", Bind::bound(&mut uv))
            .trailing_icon(icon("chevron_down"))
            .tooltip("UV")
            .variant(Variant::GHOST)
            .active_look(ActiveLook::Pressed)
            .enabled(view.uv)
            .show(ui);
        if uv != view.uv {
            acts.push(Act::View(json!({"uv": uv})));
        }
        for (glyph, name, parameter, on) in
            [("info-italic", "Image Information", "information", view.information), ("histogram", "Display Histogram", "histogram", view.histogram)]
        {
            let mut value = on;
            ToggleButton::new(tr(name), Bind::bound(&mut value))
                .icon(icon(glyph))
                .icon_only()
                .tooltip(tr(name))
                .active_look(ActiveLook::Pressed)
                .glyphs(GlyphRole::ToolRail)
                .show(ui);
            if value != on {
                acts.push(Act::View(json!({parameter: value})));
            }
        }
    });

    if view.background.is_some() {
        background_row(ui, &mut acts, view.background_mix);
    }

    for act in acts {
        match act {
            Act::View(parameters) => {
                app.run("view.2d", parameters);
            }
            #[cfg(not(target_arch = "wasm32"))]
            Act::Background => background_image(app),
            #[cfg(not(target_arch = "wasm32"))]
            Act::Save => super::save_image(app),
            Act::Copy => {
                copy_image(app, ui.ctx());
            }
        }
    }
}

/// Choose the image file to cross-fade with the picture
#[cfg(not(target_arch = "wasm32"))]
fn background_image(app: &mut MaterialCraftApp) {
    let dialog = craft_host::PickRequest::open("import").title(tr("Load Background Image")).filter("Images", materialcraft_engine::formats::IMAGE_EXTENSIONS);
    crate::native_dialogs::ask(app, dialog, crate::native_dialogs::Then::BackgroundImage);
}

/// Put the image on the clipboard as the view draws it; `None` when nothing was copied (no image, a refused buffer, a
/// clipboard that would not take it), each with a toast saying so.
pub(crate) fn copy_image(app: &mut MaterialCraftApp, context: &egui::Context) -> Option<serde_json::Value> {
    let snapshot = match super::copy_snapshot(app) {
        Ok(snapshot) => snapshot?,
        Err(message) => {
            app.toast(message.to_owned(), false);
            return None;
        }
    };
    let (result, output) = app.run_with_display_snapshot("view.2d.copyImage", json!({}), snapshot);
    let (width, height, pixels, premultiplied) = output?.into_image()?;

    let size = [width as usize, height as usize];
    let image = if premultiplied { egui::ColorImage::from_rgba_premultiplied(size, &pixels) } else { egui::ColorImage::from_rgba_unmultiplied(size, &pixels) };
    match ClipboardHandle::of(context).offer(&[ClipItem::Image(Arc::new(image))]) {
        Ok(_) => {
            app.toast(tr("Image copied to the clipboard"), false);
            result
        }
        Err(error) => {
            app.toast(format!("{}: {error}", tr("The image could not be copied")), true);
            None
        }
    }
}

/// Choose what the view shows: another output of the graph when an output node is shown, else another output of the
/// shown node. Returns the `view.2d` parameters of the row picked this pass.
fn output_menu(ui: &mut Ui, choices: &[OutputChoice], outputs: bool) -> Option<serde_json::Value> {
    let name = tr("Select output");
    // The icon draws its own arrow
    let opener = IconButton::new(icon("output-pick"))
        .label(name)
        .tooltip(name)
        .popup(PopupKind::Menu)
        .popup_mark(PopupMark::None)
        .glyphs(GlyphRole::ToolRail)
        .enabled(outputs || choices.len() > 1)
        .show(ui);

    // Measuring the button must not clear the open menu's keyboard shortcuts and trigger another repaint
    if !craft_ui::runtime::measure::effect(ui.ctx(), "2D output menu") {
        return None;
    }

    let mut chosen = None;
    Menu::new(name).values().opened_by(&opener.response, Trigger::Press).show(ui, |ui, _| {
        for choice in choices {
            if MenuItem::new(choice.label.clone()).radio_mark(choice.current).show(ui).ran {
                chosen = Some(choice.parameters.clone());
            }
        }
    });
    chosen
}

/// The row under the toolbar while a background image is loaded: close it, load another, and the cross-fade between the
/// picture (left) and the background image (right) with the reset to the middle
fn background_row(ui: &mut Ui, acts: &mut Vec<Act>, mix: f32) {
    Bar::new(tr("Background image tools"), BarKind::Tool).compact().show(ui, |ui, _| {
        let close = tr("Close");
        if IconButton::new(icon("close")).label(close).tooltip(close).show(ui).clicked() {
            acts.push(Act::View(json!({"background": serde_json::Value::Null})));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let load = tr("Load Background Image");
            if IconButton::new(icon("folder_open")).label(load).tooltip(load).show(ui).clicked() {
                acts.push(Act::Background);
            }
        }
        let source = tr("Source Image");
        if IconButton::new(icon("chevron_left")).label(source).tooltip(source).show(ui).clicked() {
            acts.push(Act::View(json!({"backgroundMix": 0.0})));
        }
        let mut value = f64::from(mix);
        Slider::new(Bind::bound(&mut value).reset(0.5), 0.0..=1.0).label(tr("Mix of the Source Image and the Background Image")).step(0.01).show(ui);
        if (value - f64::from(mix)).abs() > f64::EPSILON {
            acts.push(Act::View(json!({"backgroundMix": value})));
        }
        let background = tr("Background Image");
        if IconButton::new(icon("chevron_right")).label(background).tooltip(background).show(ui).clicked() {
            acts.push(Act::View(json!({"backgroundMix": 1.0})));
        }
        let reset = tr("Reset");
        if IconButton::new(icon("shuffle")).label(reset).tooltip(reset).show(ui).clicked() {
            acts.push(Act::View(json!({"backgroundMix": 0.5})));
        }
    });
}
