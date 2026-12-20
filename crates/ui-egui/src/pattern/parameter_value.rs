use crate::{MaterialCraftApp, i18n::tr};
use craft_behavior::value::EditEvents;
use craft_ui::contract::{Props as _, Show as _, Sizing};
use egui::Ui;
use materialcraft_engine::core::Value;
use materialcraft_engine::nodes::ParameterDefinition;

/// A pattern node's parameter as the material panel shows a node parameter: its caption over its control, italic with
/// " *" while `unsaved`. The pattern, blending and filtering numbers pick from their named choices.
pub(super) fn show(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    owner: materialcraft_engine::core::NodeId,
    node: u32,
    definition: &ParameterDefinition,
    stored: Option<&Value>,
    unsaved: bool,
    actions: crate::properties::parameter::Actions<'_>,
) {
    let parameter = definition.id;
    let value = stored.unwrap_or(&definition.default);
    let send = |app: &mut MaterialCraftApp, events: &EditEvents<Value>| {
        let _ = crate::edit_commit::send(
            app,
            events,
            "graph.pattern.edit",
            |v| serde_json::json!({"id":owner.0,"edit":materialcraft_engine::PatternEdit::Value{id:node,parameter:parameter.into(),value:Some(v.clone())},"merge":true}),
        );
    };
    if parameter == "imageindex"
        && let Some(current) = value.as_i32()
    {
        let target = materialcraft_engine::GraphTarget::active(&app.session);
        let images = target
            .get(&app.session)
            .ok()
            .and_then(|graph| {
                let fx = graph.node(owner).ok()?;
                let package = target.package(&app.session).ok()?;
                Some(crate::function::properties::image_slots(package, graph, fx, true, stored.and_then(Value::as_i32)))
            })
            .unwrap_or_default();
        let entries: Vec<_> = images.iter().map(|index| craft_ui::contract::Entry::new(*index, index.to_string())).collect();
        let label = tr(definition.label);
        crate::properties::caption::line(ui, |ui| crate::properties::caption::caption(ui, label, unsaved), actions);
        let picked = craft_ui::pickers::Select::new(label, craft_ui::contract::Bind::given(current), &entries).sizing(Sizing::FillWidth).show(ui);
        send(app, &picked.events.map(Value::Int));
        return;
    }

    if parameter == "opacity"
        && let Some(rgba) = value.as_vec4()
    {
        use crate::view3d::property_colors::{self, Channels};
        let label = tr(definition.label);
        crate::properties::caption::line(ui, |ui| crate::properties::caption::caption(ui, label, unsaved), actions);
        let grayscale =
            app.session.graph().ok().and_then(|g| g.node(owner).ok()).and_then(|n| n.params.get("color_mode")).and_then(Value::as_bool) == Some(false);
        let events = if grayscale {
            let level = if matches!(value, Value::Float(_)) { rgba[0] } else { (rgba[0] + rgba[1] + rgba[2]) / 3.0 };
            property_colors::grayscale(app, ui, (owner, node, parameter), label, level).map(|v| {
                if v == level {
                    value.clone()
                } else if matches!(value, Value::Float(_)) {
                    Value::Float(v)
                } else {
                    Value::Float4([v, v, v, 1.0])
                }
            })
        } else {
            let rgba = if let Value::Float(opacity) = value { [1.0, 1.0, 1.0, *opacity] } else { rgba };
            property_colors::graph_input(app, ui, (owner, node, parameter), label, rgba, Channels::Rgba).map(Value::Float4)
        };
        send(app, &events);
        return;
    }

    let options: &[(i32, &str)] = match parameter {
        "patterntype" => &[
            (0, "None"),
            (1, "Input image"),
            (2, "Square"),
            (3, "Disc"),
            (4, "Paraboloid"),
            (5, "Bell"),
            (6, "Gaussian"),
            (7, "Thorn"),
            (8, "Pyramid"),
            (9, "Brick"),
            (10, "Gradation"),
            (11, "Waves"),
            (12, "Half bell"),
            (13, "Ridged bell"),
            (14, "Crescent"),
            (15, "Capsule"),
            (16, "Cone"),
            (17, "Offset gradation"),
            (18, "Hemisphere"),
        ],
        "blendingmode" => &[(0, "Add"), (1, "Max"), (2, "Alpha blend")],
        "imagefiltering" => &[(0, "Bilinear with mipmaps"), (1, "Bilinear"), (2, "Nearest")],
        _ => {
            // The rows the material panel draws, the edits sent as pattern edits of the value's own type
            let current = value.clone();
            let mut out = |app: &mut MaterialCraftApp, events: &EditEvents<serde_json::Value>| {
                send(app, &events.clone().map(|shown| current.coerce_json(&shown).unwrap_or_else(|| current.clone())));
            };
            crate::properties::parameter::param_row_with(app, ui, owner, definition, value.clone(), unsaved, definition.hard_limits(), &mut out, actions);
            return;
        }
    };
    if let Some(current) = value.as_i32() {
        crate::properties::caption::line(ui, |ui| crate::properties::caption::caption(ui, tr(definition.label), unsaved), actions);
        let entries: Vec<_> = options.iter().map(|(id, label)| craft_ui::contract::Entry::new(*id, tr(label))).collect();
        let response = craft_ui::pickers::Select::new(tr(definition.label).to_owned(), craft_ui::contract::Bind::given(current), &entries)
            .placeholder(tr("Custom"))
            .sizing(Sizing::FillWidth)
            .show(ui);
        send(app, &response.events.map(Value::Int));
    }
}
