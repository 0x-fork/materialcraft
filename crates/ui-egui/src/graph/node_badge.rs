use super::{NodePalette, NodeType};
use craft_behavior::IconId;
use craft_i18n::Direction;
use craft_ui::{
    primitives::{Draw, Glyph, IconSpec, PaintShape, paint_icon},
    style::{StyleCx, UiTokens, rgba_color},
};
use egui::{Color32, CornerRadius, Painter, Rect};

/// The toolbar's coloured node square and glyph fitted to a menu or list's leading icon slot.
#[derive(craft_ui::contract::MemoProps)]
pub(crate) struct NodeBadge {
    glyph: Option<IconId>,
    routing_dot: bool,
    tone: Color32,
    ink: Color32,
    glyph_share: f32,
}

impl NodeBadge {
    pub(super) fn new(node: NodeType<'_>, palette: &NodePalette, cx: &StyleCx<'_>) -> Self {
        let tone = palette.tone(node);
        let ink = palette.material.glyph_ink(tone, cx.contrast());

        // Scale the toolbar's large glyph and standard control together to fit the row
        let glyph_share = (cx.tokens.size.icon.lg / cx.tokens.size.control.md.max(1.0)).min(1.0);
        Self { glyph: node.icon(), routing_dot: node.is_routing_dot(), tone: rgba_color(tone), ink: rgba_color(ink), glyph_share }
    }

    pub(super) fn icon(&self) -> IconSpec<'_> {
        if self.routing_dot
            && let Some(glyph) = &self.glyph
        {
            return IconSpec::svg(glyph.clone());
        }
        IconSpec::glyph(self)
    }

    fn glyph_rect(&self, rect: Rect) -> Rect {
        Rect::from_center_size(rect.center(), rect.size() * self.glyph_share)
    }
}

impl Glyph for NodeBadge {
    fn directional(&self) -> bool {
        true
    }

    fn paint(&self, painter: &Painter, tokens: &UiTokens, rect: Rect, _color: Color32, mirrored: bool) {
        painter.rect_filled(rect, 0.0, self.tone);
        if let Some(glyph) = &self.glyph {
            let direction = if mirrored { Direction::Rtl } else { Direction::Ltr };
            let icon = IconSpec::svg(glyph.clone()).data_color(self.ink.into());
            paint_icon(painter, tokens, direction, self.glyph_rect(rect), &icon);
        }
    }

    fn paint_draw(&self, draw: &Draw<'_>, rect: Rect, _color: Color32, _mirrored: bool) {
        draw.data_fill(&PaintShape::Rect(rect, CornerRadius::ZERO), self.tone.into());
        if let Some(glyph) = &self.glyph {
            draw.data_icon(self.glyph_rect(rect), &IconSpec::svg(glyph.clone()), self.ink.into());
        }
    }
}
