use super::caption::marked;
use super::{input::input_editor, parameter::param_row, section};
use crate::graph::{NodePalette, NodeType};
use crate::{MaterialCraftApp, edit_commit, i18n::tr};
use craft_behavior::IconId;
use craft_theme::Srgba;
use craft_theme::variant::Tone;
use craft_ui::buttons::Button;
use craft_ui::choice::{Swatch, SwatchShape};
use craft_ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui::display::{Shade, Text};
use craft_ui::layout_components::{Row, Stack};
use craft_ui::notices::Notice;
use craft_ui::primitives::IconSpec;
use craft_ui::runtime::env::Env;
use craft_ui::style::{StyleCx, TypeRole};
use craft_ui::text::TextField;
use egui::Ui;
use materialcraft_engine::core::{BaseParameter, ExposedParameter, ParameterInheritance, Value};
use materialcraft_engine::nodes::ParameterDescriptor;
use serde_json::json;

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, node: &materialcraft_engine::core::Node) {
    let definition = materialcraft_engine::nodes::find(&node.def);

    if !definition.is_some_and(|definition| definition.atomic) {
        // Header: label (renamable) and description
        let color = {
            let env = Env::of(ui);
            let cx = StyleCx::of_env(ui.ctx(), &env);
            NodePalette::from_style(&cx).tone(NodeType::Material(&node.def))
        };

        let label = if node.label.is_empty() { crate::graph::node_label(node) } else { node.label.clone() };
        let events = Row::new()
            .show(ui, |ui, _| {
                let _ = Swatch::new(tr("Node colour"), Srgba::from(color)).shape(SwatchShape::Bar).read_only(true).show(ui);
                TextField::new(tr("Node label"), Bind::given(label.clone())).role(TypeRole::Heading).sizing(Sizing::FillWidth).show(ui).events.clone()
            })
            .inner
            .unwrap_or_default();
        let _ = edit_commit::send(app, &events, "graph.node.rename", |label| json!({"id": node.id.0, "label": label}));
        if let Some(definition) = definition
            && !definition.description.is_empty()
        {
            let _ = Text::new(definition.description.to_string()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        }
    }
    if let Some(response) = app.session.cooked.nodes.get(&node.id)
        && let Some(entry) = &response.error
    {
        let _ = Notice::new(Tone::Bad, entry.to_string()).show(ui);
    }

    let saved = super::caption::saved_node(app, node.id).cloned();
    // A node that makes no image has no image base parameters
    if has_image_base(&node.def) {
        let unsaved = BaseParameter::ALL.map(|p| saved.as_ref().is_some_and(|saved| p.value(&saved.base) != p.value(&node.base)));
        base_section(app, ui, node, unsaved);
    }

    if node.is_graph_port() {
        super::graph_port::show(app, ui, node);
        return;
    }
    if node.def == "dot" {
        section(ui, "specific", tr("Specific parameters"), |ui| {
            let Ok(graph) = app.session.graph() else { return };
            let options = graph.nodes.iter().filter(|n| n.id != node.id && n.def == "dot").filter_map(|n| Some((n.id.0, n.portal.as_deref()?.name.clone())));
            let source = graph.input_of(node.id, "input").map(|w| w.from.0);
            let (name, link) = super::portal::fields(ui, node.portal.as_deref(), source, options);
            let _ = edit_commit::send(app, &name, "graph.node.portal", |v| json!({"id":node.id.0,"name":v}));
            let _ = edit_commit::send(app, &link, "graph.node.portal", |v| json!({"id":node.id.0,"source":v}));
        });
        return;
    }

    // The node's parameters come before its value inputs
    'own: {
        // Compare against the saved package to mark unsaved parameters
        let unsaved = |id: &str| saved.as_ref().is_some_and(|saved| saved.params.get(id) != node.params.get(id));
        if node.def == "graph_instance" {
            let any = saved.as_ref().is_some_and(|saved| saved.params != node.params);
            section(ui, "instance", &marked(tr("Instance parameters"), any), |ui| instance_params(app, ui, node, saved.as_ref().map(|saved| &saved.params)));
            break 'own;
        }

        let Some(definition) = definition else { break 'own };

        if definition.params.is_empty() {
            break 'own;
        }

        let parameters = inspector_parameters(definition);
        let any = parameters.iter().any(|parameter| unsaved(parameter.id));
        let mut auto = false;
        let mut edit_pattern = false;
        super::section::with_controls(
            ui,
            "specific",
            &marked(tr("Specific parameters"), any),
            |ui| {
                if node.def == "fx_map" {
                    let literal = !node.functions.contains_key("opacity") && !node.bindings.contains_key("opacity");
                    auto |= Button::new(tr("Auto level")).enabled(literal).show(ui).clicked();
                    edit_pattern |= Button::new(tr("Edit")).show(ui).clicked();
                }
            },
            |ui| {
                if node.def == "levels" {
                    let slot = ui.make_persistent_id((materialcraft_engine::GraphTarget::active(&app.session), node.id, "levels values"));
                    let mut values = ui.data_mut(|d| d.get_temp::<bool>(slot)).unwrap_or(false);
                    let modes = [craft_ui::contract::Entry::new(false, tr("Histogram")), craft_ui::contract::Entry::new(true, tr("Values"))];
                    let _ = craft_ui::choice::Segmented::new(tr("Levels view"), Bind::bound(&mut values), &modes).show(ui);
                    ui.data_mut(|d| d.insert_temp(slot, values));
                    if values {
                        for key in ["in_low", "in_high", "in_mid", "out_low", "out_high", "clamp_intermediate"] {
                            if let Some(p) = definition.param(key) {
                                specific_row(app, ui, node, p, unsaved(key));
                            }
                        }
                    } else {
                        crate::levels_editor::show(app, ui, node);
                    }
                }

                for parameter in &parameters {
                    let driven = |id: &str| node.functions.contains_key(id) || node.bindings.contains_key(id);

                    // A literal value; a driven one is known only when the graph cooks, so it gives none
                    let value = |id: &str| {
                        (!driven(id))
                            .then(|| node.params.get(id).or_else(|| definition.params.iter().find(|other| other.id == id).map(|other| &other.default)))
                            .flatten()
                    };

                    // Inactive settings stay visible but disabled
                    // Keep driven rows editable so the function or binding can be removed
                    let connected = |port: &str| app.session.graph().ok().and_then(|graph| graph.input_of(node.id, port)).is_some();
                    let active = match (node.def.as_str(), parameter.id) {
                        ("sharpen", "keep_alpha") => app.session.graph().is_ok_and(|g| {
                            g.input_of(node.id, "input")
                                .is_none_or(|wire| materialcraft_engine::nodes::graph_interface::output_type(g, wire.from, &wire.from_port) != 2)
                        }),
                        _ => applies(&node.def, parameter.id, value, connected),
                    };
                    ui.add_enabled_ui(driven(parameter.id) || active, |ui| {
                        if parameter.id == "matrix" && matches!(node.def.as_str(), "transformation" | "text") && !driven(parameter.id) {
                            let current = node.params.get(parameter.id).unwrap_or(&parameter.default);
                            super::transform_action::show(app, ui, node.id, parameter.id, current);
                            super::section::section_closed(ui, "transform-matrix", tr("Edit matrix values"), |ui| {
                                specific_row(app, ui, node, parameter, unsaved(parameter.id));
                            });
                        } else {
                            specific_row(app, ui, node, parameter, unsaved(parameter.id));
                        }
                    });
                }
                if node.def == "curve" {
                    let graph = app.session.graph().ok();
                    let color = graph
                        .and_then(|g| {
                            g.input_of(node.id, "input").map(|w| materialcraft_engine::nodes::graph_interface::output_type(g, w.from, &w.from_port) == 1)
                        })
                        .unwrap_or(false);
                    let key = ui.make_persistent_id((materialcraft_engine::GraphTarget::active(&app.session), node.id, "curve channel"));
                    let channels = materialcraft_engine::nodes::atomic::CURVE_CHANNELS;
                    let choices: Vec<_> = if color {
                        channels.iter().enumerate().map(|(i, (_, label))| craft_ui::contract::Entry::new(i, tr(label))).collect()
                    } else {
                        vec![craft_ui::contract::Entry::new(0, tr("Luminance"))]
                    };
                    let mut selected = if color { ui.data_mut(|d| d.get_temp::<usize>(key)).unwrap_or(0) } else { 0 };
                    let _ = craft_ui::pickers::Select::new(tr("Curve channel"), Bind::bound(&mut selected), &choices).show(ui);
                    if color {
                        ui.data_mut(|d| d.insert_temp(key, selected));
                    }
                    if let Some(p) = channels.get(selected).and_then(|(key, _)| definition.param(key)) {
                        specific_row(app, ui, node, p, unsaved(p.id));
                    }
                }
            },
        );
        if auto {
            app.run("graph.node.fx_map.auto_level", json!({"id":node.id.0}));
        }
        if edit_pattern {
            app.run("graph.select", json!({"ids":[node.id.0]}));
            crate::graph::actions::invoke(app, ui.ctx(), "graph.node.edit", &serde_json::Value::Null);
        }
    }
    crate::value_input_editor::show(app, ui, node);
}

/// Presentation order for composite inspectors. The catalog still owns the parameter types, ranges and editors.
fn inspector_parameters(def: &materialcraft_engine::nodes::NodeDefinition) -> Vec<&materialcraft_engine::nodes::ParameterDefinition> {
    let order: &[&str] = match def.id {
        "bitmap" => &["color_mode", "resource", "resize_mode", "resize_method", "alignment", "padding"],
        "blend" => &["opacity", "mode", "color_blending", "crop"],
        "curve" => &["expose", "repeat"],
        "distance" => &["color_mode", "distance", "combine", "metric"],
        "gradient_dynamic" => &["repeat", "orientation", "position"],
        "gradient_map" => &["color_mode", "repeat", "gradient"],
        "fx_map" => &["color_mode", "background", "render_region", "tiling_region", "cull_outside", "roughness", "opacity"],
        "pixel_processor" => &["color_mode", "function"],
        "svg" => &["color_mode", "background", "resource"],
        "text" => &["color_mode", "text", "fontdata", "fontsize", "alignment", "matrix", "position", "background", "font_color"],
        "transformation" => &["matrix", "offset", "mip_mode", "mip_level", "matte", "filtering"],
        // The histogram editor already edits and saves the five levels.
        "levels" => &[],
        _ => return def.params.iter().collect(),
    };
    order.iter().filter_map(|id| def.param(id)).collect()
}

/// One node parameter's row; a parameter that accepts a function is drawn with its function control.
pub(super) fn specific_row(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    node: &materialcraft_engine::core::Node,
    parameter: &materialcraft_engine::nodes::ParameterDefinition,
    changed: bool,
) {
    let current = node.params.get(parameter.id).cloned().unwrap_or_else(|| parameter.default.clone());
    if let Some(descriptor) = ParameterDescriptor::for_node(&app.session.pkg, node, parameter.id)
        && descriptor.supports_function
    {
        super::parameter_control::row(app, ui, node, &descriptor, None, |app, ui, actions| {
            param_row(app, ui, node.id, &node.def, parameter, current.clone(), changed, actions)
        });
    } else {
        param_row(app, ui, node.id, &node.def, parameter, current, changed, &mut |_| {});
    }
}

/// Whether the node produces an image of its own to which base parameters apply.
fn has_image_base(def: &str) -> bool {
    !matches!(def, "input_value" | "output" | "dot")
}

/// Base controls can be replayed while the pointer edits a node-specific parameter.
#[derive(craft_ui::contract::MemoProps)]
struct BaseSection<'a> {
    target: (u64, usize, u64),
    authored: u64,
    unsaved: [bool; 6],
    linked: Option<bool>,
    input_size: bool,
    inherited: Option<(u8, i32, [bool; 2])>,
    driven: Option<(u64, bool, Option<u64>)>,
    language: String,
    live_edit: Option<u64>,
    #[memo_props(covered_by = "authored", reason = "only the node's base parameters and input-size inheritance are shown")]
    node: &'a materialcraft_engine::core::Node,
    #[memo_props(covered_by = "driven", reason = "the other inputs are the saved marks, link, inherited fields, language and scripted requests above")]
    app: &'a mut MaterialCraftApp,
}

fn base_section(app: &mut MaterialCraftApp, ui: &mut Ui, node: &materialcraft_engine::core::Node, unsaved: [bool; 6]) {
    let target = (app.session.document_id, app.session.graph, node.id.0);
    let key = ui.make_persistent_id(("base values", target));
    // A function-driven row also reads graph bindings and the latest successful evaluation
    let result = app.session.cooked.nodes.get(&node.id);
    let driven = (!node.base.functions.is_empty())
        .then(|| (app.session.revision(), crate::cook::preview_ready(app), result.filter(|r| r.error.is_none()).map(|r| r.key)));
    let authored = if let Some((revision, _, _)) = driven {
        revision
    } else {
        ui.data_mut(|data| {
            let (base, version) = data.get_temp_mut_or_insert_with(key, || (node.base.clone(), 0_u64));
            if *base != node.base {
                base.clone_from(&node.base);
                *version = version.wrapping_add(1);
            }
            *version
        })
    };
    let view = BaseSection {
        target,
        authored,
        unsaved,
        driven,
        linked: app.size_links.get(&(materialcraft_engine::GraphTarget::active(&app.session), node.id)).copied(),
        input_size: node.base.size_mode == materialcraft_engine::core::SizeMode::RelativeToInput && inherits_image_size(app, node),
        inherited: result.map(|r| (r.base.format as u8, r.base.pixel_ratio, r.base.tiling)),
        language: app.ui.prefs.language.clone(),
        live_edit: (app.hooks.parameter_menu.is_some() || app.pending_text.is_some()).then(|| ui.ctx().cumulative_pass_nr()),
        node,
        app,
    };
    craft_ui::contract::MemoView::new("base-properties", view, |view, ui| {
        let title = marked(tr("Base parameters"), view.unsaved.contains(&true));
        section(ui, "base", &title, |ui| base_params(view.app, ui, view.node));
    })
    .shown_out_of_view()
    .show(ui);
}

fn base_params(app: &mut MaterialCraftApp, ui: &mut Ui, node: &materialcraft_engine::core::Node) {
    for parameter in BaseParameter::ALL {
        let descriptor = ParameterDescriptor::base(parameter);
        let driven = super::parameter_control::row(app, ui, node, &descriptor, Some(parameter), |_, _, _| {});
        let inheritance = parameter.inheritance(&node.base);
        ui.push_id(parameter, |ui| {
            if !driven && parameter == BaseParameter::OutputSize {
                size_control(app, ui, node);
            } else if !driven {
                let mut value = parameter.value(&node.base);
                let editable = inheritance == ParameterInheritance::Absolute || matches!(parameter, BaseParameter::PixelSize | BaseParameter::RandomSeed);
                if !editable && let Some(result) = app.session.cooked.nodes.get(&node.id) {
                    value = match parameter {
                        BaseParameter::Format => {
                            BaseParameter::Format.value(&materialcraft_engine::core::BaseParameters { format: result.base.format, ..Default::default() })
                        }
                        BaseParameter::PixelRatio => Value::Int(result.base.pixel_ratio),
                        BaseParameter::Tiling => Value::Int(i32::from(result.base.tiling[0]) | (i32::from(result.base.tiling[1]) << 1)),
                        _ => value,
                    };
                }

                let value = if descriptor.options.is_empty() { value } else { Value::Enum(value.as_i32().unwrap_or(0).max(0) as u32) };
                let input = ExposedParameter {
                    user_data: String::new(),
                    widget: None,
                    visible_if: String::new(),
                    option_values: Vec::new(),
                    connectable: false,
                    description: String::new(),
                    editor: None,
                    clamp: false,
                    step: None,
                    id: descriptor.id.clone(),
                    label: tr(&descriptor.label).into(),
                    group: String::new(),
                    default: descriptor.default,
                    min: descriptor.min,
                    max: descriptor.max,
                    options: descriptor.options,
                };

                // A stack lets the control fill the panel as in production
                let _ = Stack::new().fill_width().enabled(editable).show(ui, |ui, _| {
                    let events = super::input::input_control(app, ui, &input, &value, &input.label.clone().into(), false);
                    let _ = edit_commit::send(app, &events, "graph.node.base", |value| json!({"id": node.id, "param": parameter.identifier(), "value": value}));
                });
            }
        });
    }
}

fn size_control(app: &mut MaterialCraftApp, ui: &mut Ui, node: &materialcraft_engine::core::Node) {
    let key = (materialcraft_engine::GraphTarget::active(&app.session), node.id);
    let mut linked = app.size_links.get(&key).copied().unwrap_or(node.base.size[0] == node.base.size[1]);
    craft_ui::layout_components::Grid::new(super::FIELD_AND_ACTION).fill_width().show(ui, |ui, _| {
        Stack::new().fill_width().show(ui, |ui, _| size_axes(app, ui, node, linked));
        let original = linked;
        let _ = craft_ui::text::link_toggle(tr("Link width and height"), Bind::bound(&mut linked)).tooltip(tr("Link width and height")).show(ui);
        if linked != original {
            app.size_links.insert(key, linked);
        }
    });
}

fn size_axes(app: &mut MaterialCraftApp, ui: &mut Ui, node: &materialcraft_engine::core::Node, linked: bool) {
    use materialcraft_engine::core::{MAX_SIZE_LOG2, MIN_SIZE_LOG2, SizeMode};
    const MIN_OFFSET: i32 = -12;

    let absolute = node.base.size_mode == SizeMode::Absolute;
    let from_input = node.base.size_mode == SizeMode::RelativeToInput && inherits_image_size(app, node);
    for (axis, label) in [(0, "Width"), (1, "Height")] {
        let label = tr(label);
        let readout = if absolute {
            let pixels = 1u32 << node.base.size[axis].clamp(MIN_SIZE_LOG2 as i32, MAX_SIZE_LOG2 as i32);
            crate::i18n::trf("{pixels} px", &[("pixels", &pixels)])
        } else {
            let factor = 2f32.powi(node.base.size[axis].clamp(MIN_OFFSET, MAX_SIZE_LOG2 as i32));
            crate::i18n::trf(if from_input { "Input x {factor}" } else { "Parent x {factor}" }, &[("factor", &factor)])
        };
        super::caption::line(
            ui,
            |ui| super::caption::caption(ui, label, false),
            |ui| {
                let _ = Text::new(readout.clone()).shade(Shade::Muted).show(ui);
            },
        );
        let minimum = if absolute { MIN_SIZE_LOG2 as i32 } else { MIN_OFFSET };
        let range = f64::from(minimum)..=f64::from(MAX_SIZE_LOG2);
        let events = super::parameter::slider(label, f64::from(node.base.size[axis]), range, 0).show(ui).edit.events;
        let _ = edit_commit::send(app, &events, "graph.node.base", |exponent| {
            let mut size = node.base.size;
            size[axis] = exponent.round() as i32;
            if linked {
                size[1 - axis] = size[axis];
            }

            json!({"id": node.id, "param": "outputsize", "value": size})
        });
    }
}

/// The image connection that supplies this node's output dimensions, if it has one.
fn inherits_image_size(app: &MaterialCraftApp, node: &materialcraft_engine::core::Node) -> bool {
    let definition = materialcraft_engine::nodes::find(&node.def);
    if !node.disabled && definition.is_some_and(|def| def.generator) {
        return false;
    }
    let Ok(graph) = app.session.graph() else { return false };
    let primary = definition.and_then(|def| if node.disabled { def.bypass_input } else { def.primary_input });
    let (inputs, _) = materialcraft_engine::eval::ports(&app.session.pkg, graph, node);
    inputs.iter().any(|port| {
        port.kind != materialcraft_engine::nodes::PortKind::Value && primary.is_none_or(|id| id == port.id) && graph.input_of(node.id, &port.id).is_some()
    })
}

/// An input's value as a visibility condition reads it: integers exactly, and a float as its shortest decimal, which is
/// how the condition's own literals are read, so `input.amount == 0.1` holds for a stored 0.1.
pub(crate) fn condition_number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(value) => Some(f64::from(*value)),
        Value::Enum(value) => Some(f64::from(*value)),
        other => other.as_f32()?.to_string().parse().ok(),
    }
}

fn instance_params(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    node: &materialcraft_engine::core::Node,
    saved: Option<&std::collections::BTreeMap<String, Value>>,
) {
    let Some((_, subgraph)) = materialcraft_engine::eval::instance_graph(&app.session.pkg, node) else {
        let _ = Text::new(tr("The instanced graph is missing")).tone(Tone::Bad).show(ui);
        return;
    };

    let exposes_inputs = !subgraph.exposed.is_empty();

    // An input whose visibility condition is false for the current values is not drawn
    let value = |id: &str| {
        let entry = subgraph.exposed.iter().find(|entry| entry.id == id)?;

        // A driven input holds a stale literal: it reads its cooked value, and none while that is not current
        if node.functions.contains_key(id) || node.bindings.contains_key(id) {
            return super::parameter_control::evaluated(app, node.id, id, None).as_ref().and_then(condition_number);
        }

        if let Some(current) = node.params.get(id) {
            return condition_number(current);
        }

        // Instance arguments from wires live on the source output, not in the instance's parameter map
        if let Some(connection) = app.session.graph().ok()?.input_of(node.id, id) {
            if !crate::cook::preview_ready(app) || app.session.cooked.nodes.get(&node.id)?.error.is_some() {
                return None;
            }

            let source = app.session.cooked.nodes.get(&connection.from)?;
            if source.error.is_some() {
                return None;
            }

            let port = app.session.output_ports(connection.from).iter().position(|port| *port == connection.from_port)?;
            return source.outputs.get(port)?.as_value().and_then(condition_number);
        }

        condition_number(subgraph.inputs.get(id).unwrap_or(&entry.default))
    };
    let exposed: Vec<ExposedParameter> =
        subgraph.exposed.iter().filter(|entry| materialcraft_engine::core::visibility::visible(&entry.visible_if, value)).cloned().collect();
    if Button::new(tr("Open graph")).icon(IconSpec::svg(IconId::new("open"))).show(ui).clicked() {
        app.run("graph.select", json!({"ids": [node.id.0]}));
        let ctx = ui.ctx().clone();
        crate::menus::invoke(app, &ctx, "graph.node.edit");
        return;
    }

    if !exposes_inputs {
        let _ = Text::new(tr("This graph exposes no inputs")).shade(Shade::Muted).show(ui);
    }

    let mut groups = std::collections::BTreeMap::<&str, Vec<&ExposedParameter>>::new();
    for entry in &exposed {
        if !entry.group.is_empty() {
            groups.entry(entry.group.as_str()).or_default().push(entry);
        }
    }

    // Render each named section at its first input and leave ungrouped rows in place
    for entry in &exposed {
        let group = entry.group.as_str();
        if group.is_empty() {
            instance_param(app, ui, node, entry, saved);
        } else if let Some(entries) = groups.remove(group) {
            section(ui, &format!("instance-group-{group}"), group, |ui| {
                for &entry in &entries {
                    instance_param(app, ui, node, entry, saved);
                }
            });
        }
    }
}

/// One exposed input of an instance, with its function actions when the input accepts a function.
fn instance_param(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    node: &materialcraft_engine::core::Node,
    entry: &ExposedParameter,
    saved: Option<&std::collections::BTreeMap<String, Value>>,
) {
    let unsaved = saved.is_some_and(|saved| saved.get(&entry.id) != node.params.get(&entry.id));
    let descriptor = ParameterDescriptor::for_node(&app.session.pkg, node, &entry.id);
    let current = node.params.get(&entry.id).unwrap_or_else(|| descriptor.as_ref().map_or(&entry.default, |descriptor| &descriptor.default)).clone();
    let literal = |app: &mut MaterialCraftApp, ui: &mut Ui, actions: super::parameter::Actions<'_>| {
        ui.push_id(node.id, |ui| {
            input_editor(app, ui, entry, &current, unsaved, actions, |app, events| {
                let _ = edit_commit::send(app, events, "graph.node.param", |value| json!({"id": node.id.0, "param": entry.id, "value": value}));
            })
        });
    };
    if let Some(descriptor) = descriptor
        && descriptor.supports_function
    {
        super::parameter_control::row(app, ui, node, &descriptor, None, literal);
    } else {
        literal(app, ui, &mut |_| {});
    }
}

/// Whether parameter `id` of a `def` node affects the result, given the node's other values. Rows that do not are
/// shown disabled, as the cook functions ignore them.
fn applies<'a>(def: &str, id: &str, value: impl Fn(&str) -> Option<&'a Value>, connected: impl Fn(&str) -> bool) -> bool {
    match (def, id) {
        // Stretch covers the whole output. Native-size placement never resamples the source.
        ("bitmap", "alignment" | "padding") => value("resize_mode").is_none_or(|mode| mode.as_i32() != Some(0)),
        ("bitmap", "resize_method") => value("resize_mode").is_none_or(|mode| mode.as_i32() != Some(2)),
        // Combining needs a source image to combine with
        ("distance", "combine") => connected("source"),
        ("curve", "expose") => !connected("input"),
        // The matte level only fills transparent pixels when alpha is flattened
        // A driven controller (no literal value) keeps the row enabled
        ("grayscale_conversion", "matte") => value("flatten_alpha").is_none_or(|flatten| flatten.as_bool() == Some(true)),
        // The fixed mip level applies only in manual mip mode
        ("transformation", "mip_level") => value("mip_mode").is_none_or(|mode| mode.as_i32() == Some(1)),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::super::input::install_decimal_point_runtime;
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{By, NodeT as _, Queryable},
    };
    use materialcraft_engine::core::NodeId;

    /// Guards rows whose controller is driven: the cook may switch them on, so they stay enabled.
    #[test]
    fn a_driven_controller_keeps_its_dependent_row_enabled() {
        let off = Value::Bool(false);
        let literal = |id: &str| (id == "flatten_alpha").then_some(&off);

        assert!(!applies("grayscale_conversion", "matte", literal, |_| true), "a literal off disables the row");
        assert!(applies("grayscale_conversion", "matte", |_| None, |_| true), "a driven controller keeps it enabled");
    }

    #[test]
    fn bitmap_placement_controls_follow_the_resize_mode() {
        for (mode, placed, resampled) in
            [(Some(Value::Enum(0)), false, true), (Some(Value::Enum(1)), true, true), (Some(Value::Enum(2)), true, false), (None, true, true)]
        {
            let value = |id: &str| (id == "resize_mode").then_some(mode.as_ref()).flatten();
            assert_eq!(applies("bitmap", "padding", value, |_| false), placed);
            assert_eq!(applies("bitmap", "alignment", value, |_| false), placed);
            assert_eq!(applies("bitmap", "resize_method", value, |_| false), resampled);
        }
    }

    /// Guards each base enum showing its own value: a fresh node's Pixel ratio reads production's default, Stretch,
    /// whatever the dropdowns before it show.
    #[test]
    fn base_enums_show_their_own_values() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let id = NodeId(app.run("graph.node.add", json!({"def": "curve"})).unwrap()["id"].as_u64().unwrap());
        let mut harness = Harness::builder()
            .with_size(egui::vec2(260.0, 900.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(id).unwrap().clone();
                    base_params(app, ui, &node);
                },
                app,
            );
        harness.run();
        let shown: Vec<String> = harness.get_all(By::new().role(egui::accesskit::Role::ComboBox)).filter_map(|select| select.value()).collect();

        assert!(shown.iter().any(|value| value == "Stretch"), "the Pixel ratio select shows its default: {shown:?}");
        assert!(!shown.iter().any(|value| value == "Square"), "no select shows another parameter's value: {shown:?}");
    }

    /// Guards production's row layout: a parameter row's caption shows once (its row names it without a label of its
    /// own), every vector slider starts at the panel's edge whatever its caption's width, and a base enum's select
    /// fills the panel's width.
    #[test]
    fn parameter_rows_show_one_caption_and_line_up() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().name = "Source".into();
        app.run("graph.node.add", json!({"def": "output"})).unwrap();
        for (id, label) in [("gap", "Gap"), ("middle", "Middle size")] {
            let input = json!({"id": id, "label": label, "default": {"t": "float2", "v": [0.5, 0.5]}, "editor": "slider"});
            app.run("graph.exposed.add", input).unwrap();
        }
        app.run("file.new", json!({"name": "Target", "template": "empty"})).unwrap();
        let instance = NodeId(app.run("graph.instance.add", json!({"document": 0, "graph": "Source"})).unwrap()["id"].as_u64().unwrap());
        let width = 420.0;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(width, 1400.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(instance).unwrap().clone();
                    base_params(app, ui, &node);
                    instance_params(app, ui, &node, None);
                },
                app,
            );

        harness.run();

        for label in ["Gap", "Middle size", "Output format"] {
            let shown = harness.get_all(By::new().label(label)).filter(|node| node.accesskit_node().role() == egui::accesskit::Role::Label).count();

            assert_eq!(shown, 1, "{label} shows one caption");
        }
        let starts: Vec<f32> = harness.get_all(By::new().role(egui::accesskit::Role::Slider).label("X")).map(|slider| slider.rect().left()).collect();

        assert!(starts.len() >= 2 && starts.iter().all(|start| (start - starts[0]).abs() < 0.5), "the vector sliders start in one column: {starts:?}");
        let select = harness.get_all(By::new().role(egui::accesskit::Role::ComboBox)).map(|select| select.rect().width()).fold(0.0, f32::max);

        assert!(select > width / 2.0, "a base enum's select fills the panel: {select}");
    }

    #[test]
    fn instance_properties_show_current_source_values_and_local_overrides() {
        // Keep rounding tolerance below the exposed float's default step of 0.01
        const DISPLAY_TOLERANCE: f64 = 1e-3;

        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().name = "Source".into();
        app.run("graph.node.add", json!({"def": "output"})).unwrap();
        app.run("graph.exposed.add", json!({"id": "amount", "label": "Amount", "default": 0.25})).unwrap();
        app.run("graph.exposed.set", json!({"id": "amount", "value": 0.75})).unwrap();
        app.run("file.new", json!({"name": "Target", "template": "empty"})).unwrap();
        let instance = NodeId(app.run("graph.instance.add", json!({"document": 0, "graph": "Source"})).unwrap()["id"].as_u64().unwrap());
        let mut harness = Harness::builder().with_size(egui::vec2(420.0, 200.0)).with_context_setup(install_decimal_point_runtime).build_ui_state(
            move |ui, app: &mut MaterialCraftApp| {
                let node = app.session.graph().unwrap().node(instance).unwrap().clone();
                instance_params(app, ui, &node, None);
            },
            app,
        );
        let shown_amount = |harness: &Harness<'_, MaterialCraftApp>| {
            let field = harness.get(By::new().role(egui::accesskit::Role::SpinButton).label("Amount"));
            field.value().and_then(|text| text.parse::<f64>().ok())
        };

        harness.run();

        assert!((shown_amount(&harness).unwrap() - 0.75).abs() < DISPLAY_TOLERANCE);

        harness.state_mut().run("graph.node.param", json!({"id": instance, "param": "amount", "value": 0.5})).unwrap();
        harness.run();

        assert!((shown_amount(&harness).unwrap() - 0.5).abs() < DISPLAY_TOLERANCE);
    }

    /// Guards #452: inputs the instanced graph groups appear under their group's heading, so equal labels in
    /// different groups stay apart, and ungrouped inputs stay outside any group.
    #[test]
    fn instance_inputs_appear_under_their_graph_groups() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().name = "Source".into();
        app.run("graph.node.add", json!({"def": "output"})).unwrap();
        app.run("graph.exposed.add", json!({"id": "mix", "label": "Mix", "default": 0.5})).unwrap();
        app.run("graph.exposed.add", json!({"id": "diffuse_contrast", "label": "Contrast", "group": "Diffuse", "default": 0.25})).unwrap();
        app.run("graph.exposed.add", json!({"id": "opacity", "label": "Opacity", "default": 0.5})).unwrap();
        app.run("graph.exposed.add", json!({"id": "height_contrast", "label": "Contrast", "group": "Height", "default": 0.25})).unwrap();
        app.run("graph.exposed.add", json!({"id": "diffuse_hue", "label": "Hue", "group": "Diffuse", "default": 0.5})).unwrap();

        app.run("file.new", json!({"name": "Target", "template": "empty"})).unwrap();
        let instance = NodeId(app.run("graph.instance.add", json!({"document": 0, "graph": "Source"})).unwrap()["id"].as_u64().unwrap());
        let mut harness = Harness::builder()
            .with_size(egui::vec2(420.0, 900.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(instance).unwrap().clone();
                    instance_params(app, ui, &node, None);
                },
                app,
            );

        harness.run();
        let top = |label: &str| harness.get_all(By::new().label(label)).map(|node| node.rect().min.y).fold(f32::INFINITY, f32::min);
        let fields: Vec<f32> = harness.get_all(By::new().role(egui::accesskit::Role::SpinButton).label("Contrast")).map(|node| node.rect().min.y).collect();
        let (diffuse, hue, opacity, height) = (top("Diffuse"), top("Hue"), top("Opacity"), top("Height"));

        assert_eq!(fields.len(), 2);
        assert!(top("Mix") < diffuse, "the ungrouped input comes before the groups");
        assert!(fields.iter().any(|&y| y > diffuse && y < hue), "the first Contrast precedes Hue in Diffuse");
        assert!(hue < opacity && opacity < height, "Opacity stays between the complete Diffuse group and Height");
        assert!(fields.iter().any(|&y| y > height), "the other sits in Height");
    }

    /// Guards #453: an instance hides an input while its visibility condition is false and shows it once the
    /// controlling input changes.
    #[test]
    fn instance_inputs_follow_their_visibility_conditions() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().name = "Source".into();
        app.run("graph.node.add", json!({"def": "output"})).unwrap();
        app.run("graph.exposed.add", json!({"id": "mode", "label": "Mode", "default": 0})).unwrap();
        app.run("graph.exposed.add", json!({"id": "amount", "label": "Amount", "default": 0.5})).unwrap();
        let graph = app.session.graph_mut().unwrap();
        if let Some(amount) = graph.exposed.iter_mut().find(|entry| entry.id == "amount") {
            amount.visible_if = "input[\"mode\"] == 1".into();
        }
        app.run("file.new", json!({"name": "Target", "template": "empty"})).unwrap();
        let instance = NodeId(app.run("graph.instance.add", json!({"document": 0, "graph": "Source"})).unwrap()["id"].as_u64().unwrap());
        let mut harness = Harness::builder()
            .with_size(egui::vec2(420.0, 400.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(instance).unwrap().clone();
                    instance_params(app, ui, &node, None);
                },
                app,
            );

        harness.run();
        let shown = |harness: &Harness<'_, MaterialCraftApp>| harness.query_all(By::new().label("Amount")).count() > 0;

        assert!(!shown(&harness), "hidden while mode is 0");

        harness.state_mut().run("graph.node.param", json!({"id": instance, "param": "mode", "value": 1})).unwrap();
        harness.run();

        assert!(shown(&harness), "shown once mode is 1");
    }

    #[test]
    fn instance_visibility_reads_a_wired_value_and_keeps_literal_priority() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().name = "Source".into();
        app.run("graph.node.add", json!({"def": "output"})).unwrap();
        app.run("graph.exposed.add", json!({"id": "mode", "label": "Mode", "default": {"t": "int", "v": 0}})).unwrap();
        app.run("graph.exposed.add", json!({"id": "amount", "label": "Amount", "default": 0.5})).unwrap();
        app.run("graph.node.add", json!({"def": "input_value", "params": {"identifier": "mode", "default": {"t": "int", "v": 0}}})).unwrap();
        app.session.graph_mut().unwrap().exposed.iter_mut().find(|entry| entry.id == "amount").unwrap().visible_if = "input[\"mode\"] == 1".into();
        app.run("file.new", json!({"name": "Target", "template": "empty", "size": 16})).unwrap();
        let instance = NodeId(app.run("graph.instance.add", json!({"document": 0, "graph": "Source"})).unwrap()["id"].as_u64().unwrap());
        let source = NodeId(app.run("graph.node.add", json!({"def": "value_processor"})).unwrap()["id"].as_u64().unwrap());
        let function = materialcraft_engine::core::FunctionGraph::constant(Value::Int(1));
        app.run("graph.function.set", json!({"target": {"kind": "parameter", "node": source, "parameter": "function"}, "function": function})).unwrap();
        app.run("graph.connect", json!({"from": source, "to": instance, "toPort": "mode"})).unwrap();
        app.session.cook();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(420.0, 400.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(instance).unwrap().clone();
                    instance_params(app, ui, &node, None);
                },
                app,
            );
        harness.run();
        let shown = |harness: &Harness<'_, MaterialCraftApp>| harness.query_all(By::new().label("Amount")).count() > 0;

        assert!(harness.state().session.cooked.nodes[&instance].error.is_none());
        assert_eq!(harness.state().session.cooked.value(source, 0), Some(&Value::Int(1)));
        assert!(shown(&harness), "mode is supplied by the cooked wire");

        harness.state_mut().run("graph.function.set", json!({"target": {"kind": "parameter", "node": source, "parameter": "function"}, "function": materialcraft_engine::core::FunctionGraph::constant(Value::Int(0))})).unwrap();
        harness.state_mut().session.cook();
        harness.run();

        assert!(!shown(&harness), "the new cooked wire hides the input");

        harness.state_mut().session.dirty = true;
        harness.run();

        assert!(shown(&harness), "an unavailable cooked value leaves the input visible");

        let function = materialcraft_engine::core::FunctionGraph::constant(Value::Int(1));
        harness
            .state_mut()
            .run("graph.function.set", json!({"target": {"kind": "parameter", "node": source, "parameter": "function"}, "function": function}))
            .unwrap();
        harness.state_mut().run("graph.node.param", json!({"id": instance, "param": "mode", "value": 0})).unwrap();
        harness.state_mut().session.cook();
        harness.run();

        assert!(harness.state().session.cooked.nodes[&instance].error.is_none());
        assert_eq!(harness.state().session.cooked.value(source, 0), Some(&Value::Int(1)));
        assert!(!shown(&harness), "a stored argument takes priority over the wire");
    }

    /// Guards the review of #453: a condition reads an integer exactly and a float as the decimal it was typed as.
    #[test]
    fn visibility_conditions_compare_stored_numbers_exactly() {
        let shown = |condition: &str, value: Value| materialcraft_engine::core::visibility::visible(condition, |_| condition_number(&value));

        assert!(shown("input.x == 16777217", Value::Int(16777217)));
        assert!(shown("input.x == 0.1", Value::Float(0.1)));
        assert!(!shown("input.x == 0.1", Value::Float(0.2)));
    }

    /// Guards the review of #453: an input a function drives is not judged by its stale literal, so it stays shown while
    /// no cooked value is current.
    #[test]
    fn a_driven_input_stays_shown_while_it_has_no_cooked_value() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().name = "Source".into();
        app.run("graph.node.add", json!({"def": "output"})).unwrap();
        app.run("graph.exposed.add", json!({"id": "mode", "label": "Mode", "default": 0})).unwrap();
        app.run("graph.exposed.add", json!({"id": "amount", "label": "Amount", "default": 0.5})).unwrap();
        let graph = app.session.graph_mut().unwrap();
        if let Some(amount) = graph.exposed.iter_mut().find(|entry| entry.id == "amount") {
            amount.visible_if = "input[\"mode\"] == 1".into();
        }
        app.run("file.new", json!({"name": "Target", "template": "empty"})).unwrap();
        let instance = NodeId(app.run("graph.instance.add", json!({"document": 0, "graph": "Source"})).unwrap()["id"].as_u64().unwrap());
        if let Some(node) = app.session.graph_mut().unwrap().nodes.iter_mut().find(|node| node.id == instance) {
            node.functions.insert("mode".into(), Default::default());
        }
        let mut harness = Harness::builder()
            .with_size(egui::vec2(420.0, 400.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(instance).unwrap().clone();
                    instance_params(app, ui, &node, None);
                },
                app,
            );

        harness.run();

        assert!(harness.query_all(By::new().label("Amount")).count() > 0);
    }

    /// Guards #454: an integer list whose stored values skip numbers shows its option names, not a number slider.
    #[test]
    fn an_instance_list_with_its_own_values_shows_the_option_names() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.graph_mut().unwrap().name = "Source".into();
        app.run("graph.node.add", json!({"def": "output"})).unwrap();
        app.run("graph.exposed.add", json!({"id": "startup", "label": "Startup", "default": {"t": "int", "v": 10}})).unwrap();
        let graph = app.session.graph_mut().unwrap();
        if let Some(startup) = graph.exposed.iter_mut().find(|entry| entry.id == "startup") {
            startup.options = vec!["First".into(), "Tenth".into(), "Custom".into()];
            startup.option_values = vec![0, 10, 1000];
        }
        app.run("file.new", json!({"name": "Target", "template": "empty"})).unwrap();
        let instance = NodeId(app.run("graph.instance.add", json!({"document": 0, "graph": "Source"})).unwrap()["id"].as_u64().unwrap());
        let mut harness = Harness::builder()
            .with_size(egui::vec2(420.0, 300.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(instance).unwrap().clone();
                    instance_params(app, ui, &node, None);
                },
                app,
            );

        harness.run();

        assert!(
            harness.query_all(By::new().value("Tenth")).count() + harness.query_all(By::new().label("Tenth")).count() > 0,
            "the stored 10 shows as its name"
        );
        assert_eq!(harness.query_all(By::new().role(egui::accesskit::Role::SpinButton).label("Startup")).count(), 0, "no number field");
    }

    /// Guards #462: the matte level is disabled until flatten alpha is on, as the cook ignores it before.
    #[test]
    fn the_matte_level_is_disabled_until_alpha_is_flattened() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let id = NodeId(app.run("graph.node.add", json!({"def": "grayscale_conversion"})).unwrap()["id"].as_u64().unwrap());
        let mut harness = Harness::builder()
            .with_size(egui::vec2(320.0, 1400.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(
                move |ui, app: &mut MaterialCraftApp| {
                    let node = app.session.graph().unwrap().node(id).unwrap().clone();
                    show(app, ui, &node);
                },
                app,
            );

        harness.run();
        let check = |harness: &Harness<'_, MaterialCraftApp>, disabled: bool| {
            use egui::accesskit::Role;
            for (role, label) in [(Role::ColorWell, "Matte level"), (Role::Slider, "Grayscale"), (Role::SpinButton, "Grayscale")] {
                let control = harness.get_by_role_and_label(role, label);
                assert_eq!(control.accesskit_node().is_disabled(), disabled, "{label} ({role:?})");
            }
        };
        check(&harness, true);
        harness.state_mut().run("graph.node.param", json!({"id": id, "param": "flatten_alpha", "value": true})).unwrap();
        harness.run();
        check(&harness, false);
    }

    /// The node properties of a fresh Blur in a harness.
    fn blur_harness() -> Harness<'static, MaterialCraftApp> {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        let id = NodeId(app.run("graph.node.add", json!({"def": "blur"})).unwrap()["id"].as_u64().unwrap());
        app.session.modified = false;

        Harness::builder().with_size(egui::vec2(320.0, 1200.0)).with_context_setup(install_decimal_point_runtime).build_ui_state(
            move |ui, app: &mut MaterialCraftApp| {
                let node = app.session.graph().unwrap().node(id).unwrap().clone();
                show(app, ui, &node);
            },
            app,
        )
    }

    #[test]
    fn size_captions_include_the_smallest_absolute_size() {
        let mut harness = blur_harness();
        let graph = harness.state_mut().session.graph_mut().unwrap();
        graph.nodes[0].base.size_mode = materialcraft_engine::core::SizeMode::Absolute;
        graph.nodes[0].base.size = [0, 1];

        harness.run();

        assert!(harness.query_by_role_and_label(egui::accesskit::Role::Slider, "Width").is_some());
        assert!(harness.query_by_role_and_label(egui::accesskit::Role::Label, "1 px").is_some());
    }

    #[test]
    fn size_captions_include_the_largest_relative_offset() {
        let mut harness = blur_harness();
        let graph = harness.state_mut().session.graph_mut().unwrap();
        graph.nodes[0].base.size_mode = materialcraft_engine::core::SizeMode::RelativeToInput;
        graph.nodes[0].base.size = [13, 0];

        harness.run();

        let width = harness.get_by_role_and_label(egui::accesskit::Role::Label, "Width").rect();
        let scale = harness.get_by_role_and_label(egui::accesskit::Role::Label, "Parent x 8192").rect();
        assert!(scale.left() >= width.right() && scale.y_range().intersects(width.y_range()));

        let app = harness.state_mut();
        let blur = app.session.graph().unwrap().nodes[0].id;
        let source = app.run("graph.node.add", json!({"def":"uniform"})).unwrap()["id"].as_u64().unwrap();
        app.run("graph.connect", json!({"from":source,"fromPort":"output","to":blur.0,"toPort":"input"})).unwrap();
        harness.run();
        assert!(harness.query_by_role_and_label(egui::accesskit::Role::Label, "Input x 8192").is_some());
    }

    #[test]
    fn width_link_is_local_to_the_package_with_the_selected_node() {
        use egui::accesskit::Toggled;

        let mut harness = blur_harness();

        harness.run();
        let original = harness.state().session.document_id;
        let link = By::new().role(egui::accesskit::Role::Button).label("Link width and height");
        let lock = harness.get(link.clone()).rect();
        let tracks: Vec<_> = harness
            .query_all(By::new().role(egui::accesskit::Role::Slider))
            .filter(|n| matches!(n.accesskit_node().label().as_deref(), Some("Width" | "Height")))
            .map(|n| n.rect())
            .collect();
        assert_eq!(tracks.len(), 2);
        assert!(tracks.iter().all(|r| r.right() <= lock.left()));
        assert!(lock.center().y >= tracks[0].top() && lock.center().y <= tracks[1].bottom());
        harness.get(link.clone()).click();
        harness.run();

        assert_eq!(harness.get(link.clone()).accesskit_node().data().toggled(), Some(Toggled::False));

        let app = harness.state_mut();
        app.run("file.new", json!({"name": "Other", "template": "empty", "newPackage": true})).unwrap();
        app.run("graph.node.add", json!({"def": "blur"})).unwrap();

        harness.run();

        assert_eq!(harness.get(link.clone()).accesskit_node().data().toggled(), Some(Toggled::True));

        harness.state_mut().run("package.activate", json!({"document": original})).unwrap();
        harness.run();

        assert_eq!(harness.get(link).accesskit_node().data().toggled(), Some(Toggled::False));
    }

    /// Guards the review's parameter layout (#347): a parameter's caption sits above its control, and a slider's track
    /// lies left of its number on the same line.
    #[test]
    fn a_parameter_caption_sits_above_its_slider_and_the_track_left_of_its_number() {
        let mut harness = blur_harness();

        harness.run();

        let caption =
            harness.get_all(By::new().label("Intensity")).find(|node| node.accesskit_node().role() == egui::accesskit::Role::Label).expect("caption").rect();
        let track = harness.get_all(By::new().role(egui::accesskit::Role::Slider).label("Intensity")).next().expect("slider").rect();
        let number = harness.get_all(By::new().role(egui::accesskit::Role::SpinButton).label("Intensity")).next().expect("number").rect();
        assert!(caption.bottom() <= track.top() + 0.5, "the caption {caption:?} sits above the slider {track:?}");
        assert!(track.right() <= number.left() + 0.5, "the track {track:?} lies left of the number {number:?}");
        assert!((track.center().y - number.center().y).abs() < 4.0, "the track and the number share a line: {track:?} {number:?}");
    }

    /// A stored `f32` is a number of hundredths when it is the nearest `f32` to one, so 0.1 and 0.3 show two decimals as
    /// 0.5 does, and a value with a third decimal does not.
    #[test]
    fn single_precision_values_count_in_hundredths() {
        use crate::value_editor::in_hundredths;
        for hundredths in [0.0_f32, 0.1, 0.3, 0.5, 0.75, 1.0, 12.34] {
            assert!(in_hundredths(f64::from(hundredths)), "{hundredths}");
        }
        for other in [0.125_f32, 0.001, 0.333, 1.005] {
            assert!(!in_hundredths(f64::from(other)), "{other}");
        }
    }

    /// Ordinary material scalars show the shortest text that round-trips to the stored float.
    #[test]
    fn a_parameter_slider_shows_whole_numbers_and_preserves_fractional_precision() {
        let mut harness = blur_harness();
        harness.run();
        let id = harness.state().session.graph().unwrap().nodes.last().map(|node| node.id).unwrap();
        for value in [3.0_f32, 3.12567] {
            harness.state_mut().run("graph.node.param", json!({"id": id.0, "param": "intensity", "value": value})).unwrap();
            harness.run();
            let field = harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Intensity");
            assert_eq!(field.value().as_deref(), Some(value.to_string().as_str()));
            assert_eq!(field.accesskit_node().numeric_value().map(|shown| shown as f32), Some(value));
        }
    }

    /// Guards the review's unsaved marks (#347): an edited parameter's caption and its section title end with " *"
    /// until the package is saved.
    #[test]
    fn an_edited_parameter_shows_the_unsaved_mark_until_a_save() {
        let mut harness = blur_harness();
        harness.run();

        let shows = |harness: &Harness<'_, MaterialCraftApp>, label: &str| harness.query_all(By::new().label(label)).next().is_some();
        assert!(!shows(&harness, "Intensity *"), "a saved value carries no mark");

        let id =
            harness.state().session.selection.first().copied().or_else(|| harness.state().session.graph().unwrap().nodes.last().map(|node| node.id)).unwrap();
        harness.state_mut().run("graph.node.param", json!({"id": id.0, "param": "intensity", "value": 3.0})).unwrap();
        harness.run();

        assert!(shows(&harness, "Intensity *"), "the edited parameter is marked");
        assert!(shows(&harness, "Specific parameters *") || shows(&harness, "SPECIFIC PARAMETERS *"), "and so is its section");

        harness.state_mut().session.modified = false;
        harness.run();

        assert!(!shows(&harness, "Intensity *"), "a save clears the mark");
    }
}
