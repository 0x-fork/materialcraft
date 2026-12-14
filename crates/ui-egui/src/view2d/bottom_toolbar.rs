//! The toolbar below the image: how the pixels are shown on the left, tiling and zoom on the right

use craft_behavior::IconId;
use craft_behavior::kurbo::Size;
use craft_ui::bars::{Bar, BarKind};
use craft_ui::buttons::{IconButton, PopupMark, ToggleButton};
use craft_ui::canvas::{ViewCommands, ViewTarget};
use craft_ui::contract::{Bind, PopupKind, Props as _, Show as _, ShowContainer as _, Trigger};
use craft_ui::display::Divider;
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::primitives::IconSpec;
use craft_ui::runtime::env::Env;
use craft_ui::text::ZoomField;
use egui::{Rect, Ui, vec2};
use serde_json::json;

use super::shown::Shown;
use crate::MaterialCraftApp;
use crate::i18n::{tr, trf};
use crate::state::ImageCamera;

/// The channels the view can show: the `view.2d` id, the label and the key that picks it over the view
pub(crate) const CHANNELS: [(&str, &str, egui::Key); 5] =
    [("rgba", "RGB", egui::Key::C), ("r", "Red", egui::Key::R), ("g", "Green", egui::Key::G), ("b", "Blue", egui::Key::B), ("a", "Alpha", egui::Key::A)];

/// What a control of the bar asked for this pass, applied after the bar: the bar's body and its trailing group are
/// two closures, so neither holds the app.
enum Act {
    /// Run `view.2d` with these parameters.
    View(serde_json::Value),
    /// Apply a view command to the shown image's view.
    Zoom(ViewCommands),
    /// Take the zoom field's view.
    Field(craft_behavior::CanvasView),
    /// Fit again, until the view moves.
    Fit,
}

fn icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(IconId::new(name))
}

/// A toggle button for one boolean `view.2d` setting, named by its tooltip text
fn setting(ui: &mut Ui, acts: &mut Vec<Act>, glyph: &'static str, name: &'static str, parameter: &str, on: bool, enabled: bool) {
    let mut value = on;
    ToggleButton::new(tr(name), Bind::bound(&mut value)).icon(icon(glyph)).icon_only().tooltip(tr(name)).enabled(enabled).show(ui);
    if value != on {
        acts.push(Act::View(json!({parameter: value})));
    }
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, shown: Option<&Shown>) {
    let settings = app.session.view2d.clone();
    let channel = settings.channel.clone();
    // Zoom In, Zoom Out and 1:1 keep the view's centre, so any rect with area places it; the canvas puts it in its own.
    let unit = Rect::from_min_size(egui::Pos2::ZERO, vec2(1.0, 1.0));
    let image = shown.map(|shown| (super::viewport::image_view(app, unit, shown.size), Size::new(f64::from(shown.size[0]), f64::from(shown.size[1]))));
    let fit = app.ui.image_camera.fit;
    let mut body_acts = Vec::new();
    let mut trailing_acts = Vec::new();

    Bar::new(tr("2D view display"), BarKind::Options).compact().trailing(|ui, _| zoom_controls(ui, &mut trailing_acts, &settings, image, fit)).show(
        ui,
        |ui, _| {
            channel_menu(ui, &mut body_acts, &channel);

            // The backdrop and alpha handling only act with all channels; the bar keeps its members either way
            let all_channels = channel == "rgba";
            setting(ui, &mut body_acts, "checkerboard", "Show Checkerboard", "checkerboard", settings.checkerboard, all_channels);
            setting(ui, &mut body_acts, "columns", "Consider image is alpha premultiplied.", "premultiplied", settings.premultiplied, all_channels);
            setting(ui, &mut body_acts, "monitor", "Consider image in sRGB color space.", "srgb", settings.srgb, true);
        },
    );

    let ppp = ui.ctx().pixels_per_point();
    let scheme = Env::of(ui).view().get::<craft_behavior::ZoomScheme>();
    for act in body_acts.into_iter().chain(trailing_acts) {
        match act {
            Act::View(parameters) => {
                app.run("view.2d", parameters);
            }
            Act::Fit => app.ui.image_camera = ImageCamera::default(),
            Act::Field(view) => app.ui.image_camera = ImageCamera::from_view(&view, false),
            Act::Zoom(command) => {
                let Some((mut view, document)) = image else { continue };
                command.apply(&mut view, &ViewTarget::new(document), None, ppp, &scheme);
                app.ui.image_camera = ImageCamera::from_view(&view, false);
            }
        }
    }
}

/// The channel button, an icon with a menu mark, and its menu of radio rows, each with the key that picks it over the
/// view. The button is named for what it does and reads as a combo box with the shown channel as its value.
fn channel_menu(ui: &mut Ui, acts: &mut Vec<Act>, current: &str) {
    let label = CHANNELS.iter().find(|(id, ..)| *id == current).map_or("RGB", |(_, label, _)| label);
    let name = tr("Channels shown");
    // The tooltip names the shown channel, as the icon alone does not
    let tooltip = trf("Channels shown: {channel}", &[("channel", &tr(label))]);
    let opener = IconButton::new(icon("layers"))
        .label(name)
        .tooltip(tooltip)
        .popup(PopupKind::Menu)
        .popup_mark(PopupMark::Menu)
        .choice(tr(label))
        .selected(current != "rgba")
        .show(ui);

    // The measuring pass has no rows and would clear the open menu's keyboard shortcuts
    if !craft_ui::runtime::measure::effect(ui.ctx(), "2D channel menu") {
        return;
    }

    let mut picked = None;
    Menu::new(tr("Channels shown")).values().opened_by(&opener.response, Trigger::Press).show(ui, |ui, _| {
        for (id, label, key) in CHANNELS {
            if MenuItem::new(tr(label)).radio_mark(current == id).shortcut(key.name()).show(ui).ran {
                picked = Some(id);
            }
        }
    });
    if let Some(id) = picked {
        acts.push(Act::View(json!({"channel": id})));
    }
}

/// In reading order: tiling, sizing, Fit and 1:1; Zoom out, the zoom field and Zoom in; the zoom lock at the end. A rule
/// sets each group off from the next.
fn zoom_controls(ui: &mut Ui, acts: &mut Vec<Act>, settings: &materialcraft_engine::View2d, image: Option<(craft_behavior::CanvasView, Size)>, fit: bool) {
    let has_image = image.is_some();
    setting(ui, acts, "grid", "Toggle repeated tiling on or off", "tiled", settings.tiled, true);
    setting(ui, acts, "person-simple", "Use the physical size to display the image", "physicalSize", settings.physical_size, true);

    if IconButton::new(icon("corners-out"))
        .label(tr("Make the image fit in the view"))
        .tooltip(tr("Make the image fit in the view"))
        .selected(fit)
        .enabled(has_image)
        .show(ui)
        .clicked()
    {
        acts.push(Act::Fit);
    }
    if IconButton::new(icon("arrows-out-cardinal"))
        .label("1:1")
        .tooltip(tr("Reset the zoom by setting a 1:1 ratio between the image and the view."))
        .enabled(has_image)
        .show(ui)
        .clicked()
    {
        acts.push(Act::Zoom(ViewCommands::ActualPixels));
    }
    Divider::vertical().show(ui);

    if IconButton::new(icon("minus-circle")).label(tr("Zoom out")).tooltip(tr("Zoom out")).enabled(has_image).show(ui).clicked() {
        acts.push(Act::Zoom(ViewCommands::ZoomOut));
    }
    let field = ZoomField::new(tr("Zoom"), image.map(|(view, _)| view), image.map_or(Size::ZERO, |(_, document)| document)).show(ui);
    if let Some(view) = field.view.value() {
        acts.push(Act::Field(*view));
    }
    if IconButton::new(icon("plus-circle")).label(tr("Zoom in")).tooltip(tr("Zoom in")).enabled(has_image).show(ui).clicked() {
        acts.push(Act::Zoom(ViewCommands::ZoomIn));
    }
    Divider::vertical().show(ui);

    // The lock is named for what it keeps; its tooltip also says what each state does
    let name = tr("Maintain zoom");
    let tooltip = format!("{name}\n{}\n{}", tr("ON: Maintain pixel size"), tr("OFF: Zoom to fit largest dimension"));
    let mut maintain = settings.maintain_zoom;
    let lock = if maintain { "lock" } else { "lock_open" };
    ToggleButton::new(name, Bind::bound(&mut maintain)).icon(icon(lock)).icon_only().tooltip(tooltip).show(ui);
    if maintain != settings.maintain_zoom {
        acts.push(Act::View(json!({"maintainZoom": maintain})));
    }
}
