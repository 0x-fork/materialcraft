//! The toolbar below the image: how the pixels are shown on the left, tiling and zoom on the right

use craft_behavior::IconId;
use craft_behavior::kurbo::Size;
use craft_ui::bars::{Bar, BarKind};
use craft_ui::buttons::{ActiveLook, IconButton, PopupMark, ToggleButton};
use craft_ui::canvas::{ViewCommands, ViewTarget};
use craft_ui::contract::{Bind, Gap, PadEdges, PopupKind, Props as _, Show as _, ShowContainer as _, Trigger};
use craft_ui::display::Divider;
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::primitives::IconSpec;
use craft_ui::runtime::env::Env;
use craft_ui::style::GlyphRole;
use craft_ui::text::ZoomField;
use egui::{Rect, Sense, Ui, vec2};
use serde_json::json;

use super::shown::Shown;
use crate::MaterialCraftApp;
use crate::i18n::{tr, trf};
use crate::state::ImageCamera;

/// The channels the view can show: the `view.2d` id and label.
pub(crate) const CHANNELS: [(&str, &str); 5] = [("rgba", "RGB"), ("r", "Red"), ("g", "Green"), ("b", "Blue"), ("a", "Alpha")];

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

/// The size of the zoom field, in points
const ZOOM_FIELD: egui::Vec2 = vec2(76.0, 22.0);

fn icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(IconId::new(name))
}

/// A toggle button for one boolean `view.2d` setting, named by its tooltip text; pressed in while on
fn setting(ui: &mut Ui, acts: &mut Vec<Act>, glyph: &'static str, name: &'static str, parameter: &str, on: bool, enabled: bool) {
    let mut value = on;
    ToggleButton::new(tr(name), Bind::bound(&mut value))
        .icon(icon(glyph))
        .icon_only()
        .tooltip(tr(name))
        .active_look(ActiveLook::Pressed)
        .glyphs(GlyphRole::ToolRail)
        .enabled(enabled)
        .show(ui);
    if value != on {
        acts.push(Act::View(json!({parameter: value})));
    }
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, shown: Option<&Shown>) -> bool {
    let mut moving = false;
    let settings = app.session.view2d.clone();
    let channel = settings.channel.clone();

    // Centered zoom preserves the anchor regardless of the canvas extent
    let unit = Rect::from_min_size(egui::Pos2::ZERO, vec2(1.0, 1.0));
    let image = shown.map(|shown| (super::viewport::image_view(app, unit, shown.size), Size::new(f64::from(shown.size[0]), f64::from(shown.size[1]))));
    let fit = app.ui.image_camera.fit;
    let mut body_acts = Vec::new();
    let mut trailing_acts = Vec::new();

    // The bar stands in the middle of its deeper dock slot, its pad only at the ends
    let control = Env::of(ui).tokens.size.control.md;
    ui.add_space(((ui.available_height() - control) / 2.0).max(0.0));
    Bar::new(tr("2D view display"), BarKind::Options)
        .pad_edges(PadEdges::Inline)
        .gap(Gap::None)
        .trailing(|ui, _| zoom_controls(ui, &mut trailing_acts, &settings, image, fit))
        .show(ui, |ui, _| {
            moving = crate::viewport_toolbar::Toolbar::Image.grip(ui, &mut app.ui.view_toolbars);
            channel_menu(ui, &mut body_acts, &channel);

            // The backdrop and alpha handling only act with all channels; the bar keeps its members either way
            let all_channels = channel == "rgba";
            setting(ui, &mut body_acts, "checker-swatch", "Show Checkerboard", "checkerboard", settings.checkerboard, all_channels);
            setting(ui, &mut body_acts, "rgb-bars", "Consider image is alpha premultiplied.", "premultiplied", settings.premultiplied, all_channels);
            setting(ui, &mut body_acts, "monitor-rgb", "Consider image in sRGB color space.", "srgb", settings.srgb, true);
        });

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
    moving
}

/// The channel button, an icon with a menu mark, and its menu of radio rows. The button is named for what it does and
/// reads as a combo box with the shown channel as its value.
fn channel_menu(ui: &mut Ui, acts: &mut Vec<Act>, current: &str) {
    let label = CHANNELS.iter().find(|(id, ..)| *id == current).map_or("RGB", |(_, label)| label);
    let name = tr("Channels shown");
    // The tooltip names the shown channel, as the icon alone does not
    let tooltip = trf("Channels shown: {channel}", &[("channel", &tr(label))]);
    let opener = IconButton::new(icon("color-layers"))
        .label(name)
        .tooltip(tooltip)
        .popup(PopupKind::Menu)
        .popup_mark(PopupMark::Beside)
        .glyphs(GlyphRole::ToolRail)
        .choice(tr(label))
        .selected(current != "rgba")
        .show(ui);

    // The measuring pass has no rows and would clear the open menu's keyboard shortcuts
    if !craft_ui::runtime::measure::effect(ui.ctx(), "2D channel menu") {
        return;
    }

    let mut picked = None;
    Menu::new(tr("Channels shown")).values().opened_by(&opener.response, Trigger::Press).show(ui, |ui, _| {
        for (id, label) in CHANNELS {
            if MenuItem::new(tr(label)).radio_mark(current == id).show(ui).ran {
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
    setting(ui, acts, "grid-nine-fill", "Toggle repeated tiling on or off", "tiled", settings.tiled, true);
    setting(ui, acts, "physical-size", "Use the physical size to display the image", "physicalSize", settings.physical_size, true);

    // Pressed in while the image is fitted; a press fits it again either way
    let mut fitted = fit;
    let name = tr("Make the image fit in the view");
    ToggleButton::new(name, Bind::bound(&mut fitted))
        .icon(icon("fit-square"))
        .icon_only()
        .tooltip(name)
        .active_look(ActiveLook::Pressed)
        .glyphs(GlyphRole::ToolRail)
        .enabled(has_image)
        .show(ui);
    if fitted != fit {
        acts.push(Act::Fit);
    }
    if IconButton::new(icon("arrows-out-cardinal"))
        .label("1:1")
        .tooltip(tr("Reset the zoom by setting a 1:1 ratio between the image and the view."))
        .glyphs(GlyphRole::ToolRail)
        .enabled(has_image)
        .show(ui)
        .clicked()
    {
        acts.push(Act::Zoom(ViewCommands::ActualPixels));
    }
    Divider::vertical().show(ui);

    if IconButton::new(icon("zoom-out-dot")).label(tr("Zoom out")).tooltip(tr("Zoom out")).glyphs(GlyphRole::ToolRail).enabled(has_image).show(ui).clicked() {
        acts.push(Act::Zoom(ViewCommands::ZoomOut));
    }
    let (slot, _) = ui.allocate_exact_size(vec2(ZOOM_FIELD.x, Env::of(ui).tokens.size.control.md), Sense::hover());
    let field = ZoomField::new(tr("Zoom"), image.map(|(view, _)| view), image.map_or(Size::ZERO, |(_, document)| document))
        .show_at(ui, Rect::from_center_size(slot.center(), ZOOM_FIELD));
    if let Some(view) = field.view.value() {
        acts.push(Act::Field(*view));
    }
    if IconButton::new(icon("zoom-in-dot")).label(tr("Zoom in")).tooltip(tr("Zoom in")).glyphs(GlyphRole::ToolRail).enabled(has_image).show(ui).clicked() {
        acts.push(Act::Zoom(ViewCommands::ZoomIn));
    }
    Divider::vertical().show(ui);

    // The lock is named for what it keeps; its tooltip also says what each state does
    let name = tr("Maintain zoom");
    let tooltip = format!("{name}\n{}\n{}", tr("ON: Maintain pixel size"), tr("OFF: Zoom to fit largest dimension"));
    let mut maintain = settings.maintain_zoom;
    let lock = if maintain { "lock-small" } else { "lock-small-open" };
    ToggleButton::new(name, Bind::bound(&mut maintain))
        .icon(icon(lock))
        .icon_only()
        .tooltip(tooltip)
        .active_look(ActiveLook::Pressed)
        .glyphs(GlyphRole::ToolRail)
        .show(ui);
    if maintain != settings.maintain_zoom {
        acts.push(Act::View(json!({"maintainZoom": maintain})));
    }
}
