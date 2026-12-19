//! Material graph node kinds and their data colours.

use craft_behavior::IconId;
use craft_ui::{
    graph::{NodeFooter, NodeHeader, NodeKind, NodeShape, PortDirection},
    primitives::{Draw, IconSpec, PaintShape, TextRun, Thumbnails},
    style::{Corners, DataColor, StyleCx, SurfaceKind},
};
use materialcraft_engine::{
    core::{Node, NodeId},
    eval::Port,
};
use std::cell::{Cell, OnceCell};
use std::sync::Arc;

use super::{NodePalette, NodeType};
use crate::{MaterialCraftApp, graph::node_colors::NodeColors, thumbs::NodeThumb};

/// The side of a node card: every card of every graph type is this square.
pub(crate) const NODE_W: f32 = materialcraft_engine::NODE_CARD_SIDE;
pub(crate) const HEADER_HEIGHT: f32 = 18.0;
/// The height of the resolution caption under a card.
pub(crate) const FOOTER_HEIGHT: f32 = materialcraft_engine::NODE_CAPTION_HEIGHT;
pub(crate) const PORT_GAP: f32 = 18.0;
pub(crate) const DOT_DIAMETER: f32 = materialcraft_engine::DOT_NODE_DIAMETER;

/// Where port `index` of `count` on one edge of a square card of `side` sits, from the card's top: centred below the
/// header band, `PORT_GAP` apart, closer when that many do not fit.
pub(crate) fn port_y(index: usize, count: usize, side: f32) -> f32 {
    let room = side - HEADER_HEIGHT;
    let gap = PORT_GAP.min(room / count.max(1) as f32);
    HEADER_HEIGHT + (room - count as f32 * gap) * 0.5 + gap * 0.5 + index as f32 * gap
}

/// Function and FX-Map nodes keep their title band visible on hover.
pub(crate) fn node_header(tone: craft_theme::Rgba) -> NodeHeader {
    // The card supplies the band, hover hit testing, accessible title and tooltip. Its
    // built-in label uses regular type. The title below uses our emphasis face.
    NodeHeader::new(DataColor::new(craft_ui::style::rgba_color(tone)), HEADER_HEIGHT).ink(DataColor::new(egui::Color32::TRANSPARENT))
}

/// Draws the title in the header directly above the inline-control area. Both areas
/// use the card's horizontal padding. Only material cards constrain title size at zoom.
pub(crate) fn paint_title(
    ui: &craft_ui::contract::PaintUi<'_>,
    controls: egui::Rect,
    title: &str,
    zoom: Option<f32>,
    ink: impl FnOnce(&StyleCx<'_>) -> craft_theme::Rgba,
) {
    use craft_ui::style::TypeRole;
    ui.with_style(craft_theme::Variant::GHOST, |cx| {
        let bottom = controls.top() - cx.control().pad_x;
        let band = egui::Rect::from_x_y_ranges(controls.x_range(), bottom - HEADER_HEIGHT..=bottom);
        let size = cx.tokens.typography.label.size;
        let size = zoom.filter(|zoom| *zoom > 0.0).map_or(size, |zoom| {
            let (least, most) = super::canvas::node_text(zoom).title;
            (size * zoom).clamp(least, most) / zoom
        });
        let run = TextRun::new(title).role(TypeRole::BodyStrong).size_scale(size / cx.tokens.typography.body_strong.size).elide();
        ui.draw().text(band, &run.data_color(DataColor::new(craft_ui::style::rgba_color(ink(cx)))));
    });
}

/// Paints a dot inside its selection and error outlines.
pub(crate) fn paint_dot(draw: &Draw<'_>, rect: egui::Rect, tone: craft_theme::Rgba) {
    draw.data_fill(&PaintShape::Circle(rect.center(), rect.width() / 2.0), DataColor::new(craft_ui::style::rgba_color(tone)));
}

/// A material graph node rendered by the framework graph.
pub(crate) struct MaterialKind {
    title: String,
    def: String,
    ins: Arc<[Port]>,
    outs: Arc<[Port]>,
    footer: Option<String>,
    tooltip: Option<String>,
    texture: OnceCell<Option<(egui::TextureId, egui::Rect)>>,
    title_zoom: Cell<Option<f32>>,
    value: Option<String>,
    status: Option<String>,
    dot: bool,
    disabled: bool,
}

impl NodeKind<()> for MaterialKind {
    fn title(&self) -> &str {
        &self.title
    }
    fn port_count(&self) -> usize {
        self.ins.len() + self.outs.len()
    }
    fn port_name(&self, port: usize) -> String {
        self.ins.get(port).or_else(|| self.outs.get(port.saturating_sub(self.ins.len()))).map_or_else(String::new, |p| p.label.clone())
    }
    fn port_direction(&self, port: usize) -> PortDirection {
        if port < self.ins.len() { PortDirection::Input } else { PortDirection::Output }
    }
    fn port_offset(&self, port: usize, size: egui::Vec2) -> egui::Vec2 {
        let input = port < self.ins.len();
        let (count, index) = if input { (self.ins.len(), port) } else { (self.outs.len(), port - self.ins.len()) };
        let y = if self.dot { size.y * 0.5 } else { port_y(index, count, size.y) };
        egui::vec2(if input { 0.0 } else { size.x }, y)
    }
    fn port_tone(&self, port: usize, cx: &StyleCx<'_>) -> Option<DataColor> {
        let kind = self.ins.get(port).or_else(|| self.outs.get(port.saturating_sub(self.ins.len())))?.kind;
        Some(DataColor::new(craft_ui::style::rgba_color(cx.token_group::<NodeColors>().port(kind))))
    }

    fn header(&self, cx: &StyleCx<'_>) -> Option<NodeHeader> {
        if self.dot {
            return None;
        }

        let palette = NodePalette::from_style(cx);
        let tone = palette.tone(NodeType::Material(&self.def));
        Some(node_header(tone).overlay())
    }
    fn controls(&self, ui: &mut craft_ui::contract::PaintUi<'_>, rect: egui::Rect) -> Option<()> {
        if let Some(zoom) = self.title_zoom.get() {
            paint_title(ui, rect, &self.title, Some(zoom), |cx| {
                let palette = NodePalette::from_style(cx);
                palette.material_title_ink(palette.tone(NodeType::Material(&self.def)), cx.contrast())
            });
        }
        None
    }
    fn footer(&self) -> Option<NodeFooter<'_>> {
        self.footer.as_deref().map(|text| NodeFooter::new(text, FOOTER_HEIGHT).below())
    }
    fn shape(&self) -> NodeShape {
        if self.dot { NodeShape::Dot } else { NodeShape::Card }
    }
    fn tooltip(&self) -> Option<String> {
        self.tooltip.clone()
    }

    fn paint_body(&self, draw: &Draw<'_>, rect: egui::Rect, cx: &StyleCx<'_>) {
        if self.dot {
            let tone = NodePalette::from_style(cx).tone(NodeType::Material(&self.def));
            paint_dot(draw, rect, tone);
            if let Some(status) = &self.status {
                Self::paint_status(draw, rect, cx, status);
            }
            return;
        }

        let image_inset = cx.tokens.space.gap.tight;
        let text_inset = cx.tokens.space.gap.inline;
        if let Some((id, uv)) = self.texture.get().copied().flatten() {
            draw.surface(rect.shrink(image_inset), SurfaceKind::Well, Corners::All);
            if self.disabled {
                draw.faded(1.0 - craft_theme::Opacity::DISABLED, |draw| draw.texture(rect.shrink(image_inset * 2.0), id, uv));
            } else {
                draw.texture(rect.shrink(image_inset * 2.0), id, uv);
            }
        } else {
            // Only thumbnails extend underneath the title band
            let mut body = rect;
            body.min.y += HEADER_HEIGHT;
            if let Some(value) = &self.value {
                draw.surface(body.shrink(text_inset), SurfaceKind::Well, Corners::All);
                draw.text(body.shrink(text_inset * 2.0), &TextRun::new(value.clone()));
            } else if let Some(status) = &self.status {
                Self::paint_status(draw, body, cx, status);
            }
        }
    }
}

impl MaterialKind {
    fn paint_status(draw: &Draw<'_>, rect: egui::Rect, cx: &StyleCx<'_>, status: &str) {
        let icon = if status == "warning" { "warning" } else { "hourglass-medium" };
        draw.icon(rect.shrink(cx.tokens.space.gap.inline), &IconSpec::svg(IconId::new(icon)));
    }

    /// Card, wire and automation port indices all list inputs before outputs.
    pub(super) fn ports(&self) -> impl Iterator<Item = (&Port, bool)> {
        self.ins.iter().map(|port| (port, false)).chain(self.outs.iter().map(|port| (port, true)))
    }

    /// Build the graph face from a node and the evaluated port lists.
    pub(crate) fn new(app: &MaterialCraftApp, node: &Node, ins: Arc<[Port]>, outs: Arc<[Port]>) -> Self {
        let result = crate::cook::display_node(app, node.id);
        let image = result.and_then(|r| r.outputs.first()).and_then(materialcraft_engine::eval::NodeOutput::image_info);
        let graph = app.session.graph().ok();
        let bits = result.map_or_else(|| graph.as_ref().map_or("16", |g| g.format.bits()), |r| r.base.format.bits());
        let format = image
            .filter(|_| app.ui.prefs.display_node_format)
            .map(|([w, h], kind)| format!("{w}x{h} - {}{bits}", if kind == materialcraft_engine::image::Kind::Gray { "L" } else { "C" }));
        // Lead with the last cook time so it survives caption clipping
        let timing = result.filter(|_| app.ui.prefs.display_timings).map(|r| format!("{:.1} ms", r.ms));
        let footer = match (format, timing) {
            (Some(format), Some(timing)) => Some(format!("{timing} · {format}")),
            (format, timing) => format.or(timing),
        };

        let value = result.and_then(|r| r.outputs.first()).and_then(materialcraft_engine::eval::NodeOutput::ready_value).map(super::value_text::value_text);
        let status = result
            .map(|r| if r.error.is_some() { "warning".to_string() } else { "".to_string() })
            .filter(|s| !s.is_empty())
            .or_else(|| result.is_none().then(|| "hourglass".to_string()));
        let title = super::node_style::node_label(node);
        let tooltip = tooltip(app, node);
        Self {
            title,
            def: node.def.clone(),
            ins,
            outs,
            footer,
            tooltip,
            texture: OnceCell::new(),
            title_zoom: Cell::new(None),
            value,
            status,
            dot: node.def == "dot",
            disabled: node.disabled,
        }
    }

    pub(super) fn prepare_title(&self, hovered: bool, zoom: f32) {
        self.title_zoom.set((!hovered).then_some(zoom));
    }

    /// Request a node picture only when the graph builds its visible row.
    pub(crate) fn prepare_thumbnail(&self, app: &MaterialCraftApp, ctx: &egui::Context, id: NodeId, store: &Thumbnails<NodeThumb>) {
        if self.dot {
            return;
        }

        self.texture.get_or_init(|| {
            let result = crate::cook::display_node(app, id)?;
            let output = result.outputs.first()?;
            if let materialcraft_engine::eval::NodeOutput::DeviceValue(value) = output {
                if app.graph.inspected_node == Some(id) {
                    let ctx = ctx.clone();
                    value.request_host(move || ctx.request_repaint());
                }
                return None;
            }

            if !super::node_style::shows_preview(&self.outs) {
                return None;
            }

            output.image_info()?;
            let key = NodeThumb { cook: result.key, port: 0 };
            let state = app.thumbs.node_face(ctx, store, &key, output);
            state.shown().map(|texture| (texture.id, texture.uv()))
        });
    }

    /// The node card's document rectangle, a `NODE_W` square with its top-left corner at `pos`; a Dot centred on it.
    pub(crate) fn rect(&self, pos: [f32; 2]) -> egui::Rect {
        let position = egui::pos2(pos[0], pos[1]);
        if self.dot {
            return egui::Rect::from_center_size(position, egui::vec2(DOT_DIAMETER, DOT_DIAMETER));
        }
        egui::Rect::from_min_size(position, egui::vec2(NODE_W, NODE_W))
    }
}

/// The localized description of a node or its cook error.
fn tooltip(app: &MaterialCraftApp, node: &Node) -> Option<String> {
    if let Some(error) = crate::cook::display_node(app, node.id).and_then(|result| result.error.as_ref()) {
        return Some(error.clone());
    }
    // The hint names the node over its description.
    let description = materialcraft_engine::nodes::find(&node.def).map(|definition| crate::i18n::tr(definition.description).to_string());
    description.filter(|text| !text.is_empty()).map(|text| format!("{}\n{text}", super::node_style::node_label(node)))
}
