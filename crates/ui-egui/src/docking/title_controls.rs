//! The title buttons of a panel or graph view, in the same order docked and detached.

use super::Panel;
use super::title_actions::{self, PanelTitleAction, PanelTitleTarget};
use crate::{MaterialCraftApp, i18n::trf};
use craft_behavior::IconId;
use craft_i18n::Direction;
use craft_theme::{ControlSize, Rgba, Tokens, Variant};
use craft_ui::buttons::{IconButton, PressFocus};
use craft_ui::contract::{Meta, Props as _, Show as _};
use craft_ui::primitives::{Glyph, IconSpec, paint_icon};
use craft_ui::runtime::env::Env;
use craft_ui::style::{GlyphRole, UiTokens};
use egui::emath::GuiRounding as _;

/// Keep each title action on the same device pixel grid when a dock divider or document tab starts between pixels.
#[derive(craft_ui::contract::MemoProps)]
struct TitleGlyph {
    icon: IconId,
}

impl Glyph for TitleGlyph {
    fn directional(&self) -> bool {
        true
    }

    fn paint(&self, painter: &egui::Painter, tokens: &UiTokens, rect: egui::Rect, color: egui::Color32, mirrored: bool) {
        let scale = painter.pixels_per_point();
        let rect = egui::Rect::from_min_size(rect.min.round_to_pixels(scale), rect.size().round_to_pixels(scale));
        let direction = if mirrored { Direction::Rtl } else { Direction::Ltr };
        paint_icon(painter, tokens, direction, rect, &IconSpec::svg(self.icon.clone()).data_color(color.into()));
    }
}

// Keep the hover tint visible on both the rail and the selected toolbar
fn hover_fill(tokens: &Tokens) -> Rgba {
    const HOVER_OPACITY: f32 = 0.18;
    tokens.color.text.normal.faded(HOVER_OPACITY)
}

const TITLE_BUTTON: Variant =
    Variant::Custom(craft_theme::CustomVariant::new::<<IconButton<'static> as Meta>::StyleKey>("materialcraft.panel-title", |tokens| {
        const PRESSED_OPACITY: f32 = 0.32;
        let mut face = Variant::GHOST.resolve(tokens);
        face.fill.hover = hover_fill(tokens);
        face.fill.pressed = tokens.color.text.normal.faded(PRESSED_OPACITY);
        face.edge = None;
        face
    }));

fn can_pin(target: PanelTitleTarget) -> bool {
    matches!(target, PanelTitleTarget::Graph(_) | PanelTitleTarget::Properties | PanelTitleTarget::Panel(Panel::View2d | Panel::View3d))
}

/// A click can give a tab keyboard focus. Only keyboard or assistive navigation needs a focus ring.
/// Keep the input mode per viewport so clicking another dock window does not change this one's indication.
pub(crate) fn keyboard_navigation(ctx: &egui::Context) -> bool {
    let mode = ctx.input(|input| {
        input.raw.events.iter().rev().find_map(|event| match event {
            egui::Event::PointerButton { pressed: true, .. } | egui::Event::Touch { phase: egui::TouchPhase::Start, .. } => Some(false),
            egui::Event::Key { pressed: true, .. } => Some(true),
            egui::Event::AccessKitActionRequest(request) if request.action == egui::accesskit::Action::Focus => Some(true),
            _ => None,
        })
    });
    let id = egui::Id::unique(("dock title keyboard navigation", ctx.viewport_id()));
    ctx.data_mut(|data| {
        if let Some(keyboard) = mode {
            data.insert_temp(id, keyboard);
        }
        data.get_temp::<bool>(id).unwrap_or(false)
    })
}

pub(crate) fn focus_ring(ui: &egui::Ui, painter: &egui::Painter, rect: egui::Rect) {
    let env = Env::of(ui);
    let stroke = egui::Stroke::new(env.tokens.stroke.focus, craft_ui::style::rgba_color(env.tokens.color.text.normal));
    painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
}

/// Keep the rail on physical pixels even when the splitter or its layer has a fractional origin.
pub(crate) fn pixel_rect(ui: &egui::Ui, layer: egui::LayerId, rect: egui::Rect) -> egui::Rect {
    let screen = ui.ctx().layer_transform_to_global(layer).unwrap_or_default();
    screen.inverse() * (screen * rect).round_to_pixels(ui.ctx().pixels_per_point())
}

/// Give a lone dock tab the panel's bold caption while the dock retains its tab, menu, focus and drag target.
/// The rail spans the whole panel, including the portion outside the dock's optional host-items slot.
pub(crate) fn caption(app: &mut MaterialCraftApp, ui: &mut egui::Ui, target: PanelTitleTarget, title: &str, rect: egui::Rect, focused: bool) {
    let rect = pixel_rect(ui, ui.layer_id(), rect);
    let mut bar = ui.new_child(egui::UiBuilder::new().id_salt("panel title").max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    bar.set_clip_rect(rect);
    let env = Env::of(&bar);
    let pad = env.tokens.space.pad.control;
    bar.painter().rect_filled(rect, 0.0, craft_ui::style::rgba_color(env.tokens.color.surface.background));
    let (action, edge) = trailing(app, &mut bar, target, title, rect.shrink2(egui::vec2(pad, 0.0)));
    let face = egui::Rect::from_min_max(rect.min + egui::vec2(pad, 0.0), egui::pos2(edge - pad, rect.bottom()));
    heading(&bar, bar.painter(), target, title, face, true);
    if focused && keyboard_navigation(bar.ctx()) && face.is_positive() {
        focus_ring(&bar, bar.painter(), face);
    }

    if let Some(action) = action {
        title_actions::invoke(app, target, action);
    }
}

pub(super) fn grouped_heading(ui: &egui::Ui, layer: egui::LayerId, target: PanelTitleTarget, title: &str, rect: egui::Rect, active: bool, focused: bool) {
    let rect = pixel_rect(ui, layer, rect);
    let env = Env::of(ui);
    let colors = &env.tokens.color;
    let hovered = ui.ctx().rect_contains_pointer(layer, rect);
    let fill = if active {
        colors.surface.chrome
    } else if hovered {
        colors.surface.control
    } else {
        colors.surface.background
    };

    // Cover the native selection stroke without replacing the dock’s hit targets
    let painter = egui::Painter::new(ui.ctx().clone(), layer, rect.expand(env.tokens.stroke.focus / 2.0));
    painter.rect_filled(rect, 0.0, craft_ui::style::rgba_color(fill));
    if focused {
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(env.tokens.stroke.focus, craft_ui::style::rgba_color(fill)), egui::StrokeKind::Middle);
    }

    let mut face = rect.shrink2(egui::vec2(2.0 * env.tokens.space.pad.control, 0.0));
    if !active {
        let size = env.tokens.size.icon.md;
        let close_x = if craft_ui::runtime::windows::os_of(ui.ctx()).is_mac() {
            face.min.x += size + env.tokens.space.gap.inline;
            face.left() - env.tokens.space.gap.inline - size / 2.0
        } else {
            face.max.x -= size + env.tokens.space.gap.inline;
            face.right() + env.tokens.space.gap.inline + size / 2.0
        };

        let close = egui::Rect::from_center_size(egui::pos2(close_x, rect.center().y), egui::Vec2::splat(size));
        if ui.ctx().rect_contains_pointer(layer, close) {
            painter.rect_filled(
                close,
                craft_ui::style::UiTokens::corner(env.tokens.shape.radius.control),
                craft_ui::style::rgba_color(hover_fill(&env.tokens)),
            );
        }

        let glyph = egui::Rect::from_center_size(close.center(), egui::Vec2::splat(env.tokens.size.icon.glyph_sm));
        let icon = TitleGlyph { icon: IconId::new("close") };
        paint_icon(&painter, &env.tokens, env.direction, glyph, &IconSpec::glyph(&icon));
    }

    let band = env.tokens.typography.body_strong.line_height.max(env.tokens.size.icon.sm).min(rect.height());
    face.min.y = rect.center().y - band / 2.0;
    face.max.y = face.min.y + band;
    if !face.is_positive() {
        return;
    }

    heading(ui, &painter, target, title, face, active);
    if focused && keyboard_navigation(ui.ctx()) {
        // The native focus stroke straddles the lead tab boundary
        let stroke = egui::Stroke::new(env.tokens.stroke.focus, craft_ui::style::rgba_color(colors.text.normal));
        painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Middle);
    }
}

pub(crate) fn heading(bar: &egui::Ui, painter: &egui::Painter, target: PanelTitleTarget, title: &str, rect: egui::Rect, active: bool) {
    if !rect.is_positive() {
        return;
    }

    let env = Env::of(bar);
    let side = env.tokens.size.icon.sm;
    let icon = egui::Rect::from_center_size(egui::pos2(rect.left() + side / 2.0, rect.center().y), egui::Vec2::splat(side));
    craft_ui::primitives::paint_icon(painter, &env.tokens, env.direction, icon, &IconSpec::svg(IconId::new(title_actions::glyph(target))));
    let text = egui::Rect::from_min_max(egui::pos2(icon.right() + env.tokens.space.gap.inline, rect.top()), rect.max);
    if text.is_positive() {
        let family = egui::FontFamily::Name(craft_ui::fonts::SEMIBOLD.into());
        let family = if bar.fonts(|fonts| fonts.definitions().families.contains_key(&family)) { family } else { egui::FontFamily::Proportional };
        let ink = craft_ui::style::rgba_color(if active { env.tokens.color.text.normal } else { env.tokens.color.text.muted });
        let mut job = egui::text::LayoutJob::simple_singleline(title.to_owned(), egui::FontId::new(env.tokens.typography.body_strong.size, family), ink);
        job.wrap.max_width = text.width();
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = bar.fonts_mut(|fonts| fonts.layout_job(job));
        let at = egui::pos2(text.left(), text.center().y - galley.size().y / 2.0);
        painter.with_clip_rect(text).galley(at, galley, ink);
    }
}

/// The trailing group fits in a narrow title bar before the title takes its remaining room.
pub(crate) fn trailing(app: &MaterialCraftApp, ui: &mut egui::Ui, target: PanelTitleTarget, title: &str, rect: egui::Rect) -> (Option<PanelTitleAction>, f32) {
    let rect = pixel_rect(ui, ui.layer_id(), rect);
    let gap = Env::of(ui).tokens.space.gap.tight;
    let count = if can_pin(target) { 4.0 } else { 3.0 };
    let side = IconButton::new(IconId::new("close")).size(ControlSize::Sm).measure_in(ui, craft_behavior::Proposal::Ideal).x;
    let width = (side * count + gap * (count - 1.0)).min(rect.width());
    let bounds = egui::Rect::from_min_max(egui::pos2(rect.right() - width, rect.top()), rect.right_bottom());
    let mut buttons = ui.new_child(egui::UiBuilder::new().id_salt("title actions").max_rect(bounds).layout(egui::Layout::left_to_right(egui::Align::Center)));
    buttons.spacing_mut().item_spacing.x = gap;
    let (action, _) = show(app, &mut buttons, target, title, true);
    (action, bounds.left())
}

pub(crate) fn show(app: &MaterialCraftApp, ui: &mut egui::Ui, target: PanelTitleTarget, title: &str, active: bool) -> (Option<PanelTitleAction>, egui::Rect) {
    let key = match target {
        PanelTitleTarget::Graph(id) => format!("graph.tabs.{id}"),
        PanelTitleTarget::Properties => "properties".into(),
        PanelTitleTarget::Panel(panel) => panel.name().replace(' ', "").to_ascii_lowercase(),
    };

    let mut action = None;
    let label = |template| trf(template, &[("title", &title)]);
    let mut button = |glyph: &'static str, template, suffix, command| {
        let name = label(template);
        let pin = (command == PanelTitleAction::Pin).then(|| title_actions::is_pinned(app, target));
        let plate = pin.filter(|&pinned| pinned).map(|_| ui.painter().add(egui::Shape::Noop));
        let icon = TitleGlyph { icon: IconId::new(glyph) };
        let button = IconButton::new(IconSpec::glyph(&icon))
            .id_salt(suffix)
            .automation_key(format!("{key}.{suffix}"))
            .label(name.clone())
            .tooltip(name)
            .size(ControlSize::Sm)
            .glyphs(GlyphRole::Compact)
            .variant(TITLE_BUTTON)
            .press_focus(PressFocus::Keep)
            .show(ui);
        if let Some(pinned) = pin {
            ui.ctx().accesskit_node_builder(button.response.id, |node| node.set_toggled(pinned.into()));
        }

        if let Some(plate) = plate {
            let env = Env::of(ui);
            ui.painter().set(
                plate,
                egui::Shape::rect_filled(
                    button.response.rect,
                    craft_ui::style::UiTokens::corner(env.tokens.shape.radius.control),
                    craft_ui::style::rgba_color(env.tokens.color.state.pressed),
                ),
            );
        }

        if button.clicked() {
            action = Some(command);
        }
        button.response.rect
    };

    if active {
        if can_pin(target) {
            let pinned = title_actions::is_pinned(app, target);
            button("pin", if pinned { "Unpin {title}" } else { "Pin {title}" }, "pin", PanelTitleAction::Pin);
        }

        let floating = title_actions::is_floating(app, target);
        let maximized = title_actions::is_maximized(app, target);
        button(if floating { "app_window" } else { "float" }, if floating { "Dock {title}" } else { "Undock {title}" }, "undock", PanelTitleAction::Undock);
        button(
            if maximized { "copy" } else { "maximize_2" },
            if maximized { "Restore {title}" } else { "Maximize {title}" },
            "maximize",
            PanelTitleAction::Maximize,
        );
    }

    let close = button("close", "Close {title}", "close", PanelTitleAction::Close);
    (action, close)
}
