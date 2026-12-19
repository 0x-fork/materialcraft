use craft_ui::buttons::Button;
use craft_ui::contract::{Bind, CollectionEvent, Entry, Props as _, SelectMode, Show as _, ShowCollection as _, Sizing, Trigger};
use craft_ui::list::{List, ListRow, RowEvent, TrailingFace, TrailingPart};
use craft_ui::menu::Menu;
use craft_ui::pickers::Select;
use egui::Ui;
use materialcraft_engine::core::{Node, Value, ValueType};
use serde_json::json;

use crate::{MaterialCraftApp, edit_commit, i18n::tr};

/// The entries of a value-type menu: the index into `ValueType::ALL` stands for the type.
fn type_entries() -> Vec<Entry<usize>> {
    ValueType::ALL.iter().enumerate().map(|(index, value_type)| Entry::new(index, tr(value_type.label()))).collect()
}

/// The "Value inputs" section: a list of the input values with a trailing Remove part, and the Add menu.
pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node) {
    crate::properties::section_closed(ui, "value-inputs", tr("Value inputs"), |ui| {
        let entries: Vec<(String, ValueType)> = node.input_values.iter().map(|(name, kind)| (name.clone(), *kind)).collect();
        let source = craft_behavior::keyed(&entries, |entry: &(String, ValueType)| entry.0.clone());
        // The Properties panel scrolls, so the list takes its rows' height (16.3).
        let response = List::new(tr("Value inputs")).select(SelectMode::Single).natural_height(true).show_items(ui, &source, &mut |name, _| {
            let kind = entries.iter().find(|(entry, _)| entry == name).map_or("", |(_, kind)| kind.label());
            ListRow::new(materialcraft_engine::eval::value_input_label(name)).trailing(tr(kind)).trailing_part(
                TrailingPart::new(0),
                TrailingFace::Strong(tr("Remove").into()),
                tr("Remove"),
            )
        });
        for event in response.events {
            if let CollectionEvent::Item(name, RowEvent::Trailing { .. }) = event {
                app.run("graph.node.value_input", json!({"id": node.id.0, "name": name, "remove": true}));
            }
        }

        let add = Button::new(tr("Add value input")).show(ui);
        let picked = Menu::new(tr("Add value input")).opened_by(&add.response, Trigger::Press).pick(ui, &type_entries()).picked;
        if let Some(value_type) = picked.and_then(|index| ValueType::ALL.get(index)) {
            // The free-name rule: the first of value1..value65 not in use.
            let name = (1..=65).map(|index| format!("value{index}")).find(|name| !node.input_values.contains_key(name));
            if let Some(name) = name {
                app.run("graph.node.value_input", json!({"id": node.id.0, "name": name, "type": value_type.label()}));
            }
        }
    });
}

/// The default value row of an input-value node: its type and its value.
pub(crate) fn default_value(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node) {
    let value = node.params.get("default").cloned().unwrap_or(Value::Float(0.0));
    let mut kinds = ValueType::ALL.to_vec();
    kinds.sort_by_key(|kind| *kind as u32);
    let kind = ValueType::of(&value).unwrap_or(ValueType::Float);
    kinds.retain(|v| *v != ValueType::String || kind == ValueType::String);
    let entries: Vec<_> = kinds.into_iter().map(|v| Entry::new(v, tr(v.label()))).collect();
    crate::properties::caption::caption(ui, tr("Value type"), false);
    let picked = Select::new(tr("Value type"), Bind::given(kind), &entries).sizing(Sizing::FillWidth).show(ui).events;
    let picked = picked.map(|kind| if kind == ValueType::Float { Value::Float(1.0) } else { kind.default_value() });
    let _ = edit_commit::send(app, &picked, "graph.node.param", |value| json!({"id": node.id.0, "param": "default", "value": value}));
    let identifier = materialcraft_engine::eval::identifier(node);
    let authored = node.port_metadata.as_ref().and_then(|data| data.widget.as_ref()).and_then(|widget| widget.parameter(&identifier, &value)).or_else(|| {
        app.session.graph().ok()?.exposed.iter().find(|input| input.id == identifier && ValueType::of(&input.default) == ValueType::of(&value)).cloned()
    });
    let input = authored.unwrap_or_else(|| materialcraft_engine::core::ExposedParameter::new(&identifier, value.clone()));

    let choices = materialcraft_engine::core::GraphInputWidget::editors(kind);
    let declared = input.widget.as_deref().filter(|w| w.value_type == kind && !w.name.is_empty());
    let selected = declared.map_or(choices[0].0, |w| w.name.as_str());
    let mut entries: Vec<_> = choices.iter().map(|(key, label)| Entry::new(key.to_string(), tr(label))).collect();
    if !choices.iter().any(|(key, _)| *key == selected) {
        entries.push(Entry::new(selected.to_owned(), selected.to_owned()));
    }
    let label = tr("Editor");
    crate::properties::caption::caption(ui, label, false);
    let edits = Select::new(label, Bind::given(selected.to_owned()), &entries).sizing(Sizing::FillWidth).show(ui).events;
    let _ = edit_commit::send(app, &edits, "graph.node.input_setting", |v| json!({"id":node.id.0,"setting":"editor","value":v}));
    let edited = crate::properties::edit_input_value(app, ui, &input, &value, &tr("Value").into());
    let _ = edit_commit::send(app, &edited, "graph.node.param", |value| json!({"id": node.id.0, "param": "default", "value": value}));
    if matches!(selected, "dropdownlist" | "enumbuttons") && kind == ValueType::Integer {
        crate::properties::section_closed(ui, "input-options", tr("Options"), |ui| choice_options(app, ui, node, &input));
    }
    if matches!(selected, "" | "slider" | "angle" | "inputfield" | "sizepow2")
        && matches!(
            input.editor(),
            materialcraft_engine::core::ParameterEditor::Slider
                | materialcraft_engine::core::ParameterEditor::Input
                | materialcraft_engine::core::ParameterEditor::Angle
        )
    {
        for (key, label, number) in [("min", "Minimum", input.min), ("max", "Maximum", input.max), ("step", "Step", input.step())] {
            if key == "step" && input.editor() == materialcraft_engine::core::ParameterEditor::Angle {
                continue;
            }
            crate::properties::caption::caption(ui, tr(label), false);
            let field = craft_ui::text::NumberField::new(tr(label), Bind::given(Some(f64::from(number)))).round_trip_f32(true).sizing(Sizing::FillWidth);
            let field = match key {
                "min" => field.range(f64::from(f32::MIN)..=f64::from(input.max)),
                "max" => field.range(f64::from(input.min)..=f64::from(f32::MAX)),
                _ => field,
            };
            let events = field.show(ui).edit.events;
            let _ = edit_commit::send(app, &events, "graph.node.input_setting", |v| json!({"id":node.id.0,"setting":key,"value":v}));
        }
        let events = craft_ui::choice::Checkbox::new(Bind::given(input.clamp)).label(tr("Clamp")).show(ui).events;
        let _ = edit_commit::send(app, &events, "graph.node.input_setting", |v| json!({"id":node.id.0,"setting":"clamp","value":v}));
    }
}

fn choice_options(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node, input: &materialcraft_engine::core::ExposedParameter) {
    let options: Vec<_> = input.option_values.iter().copied().zip(input.options.iter().cloned()).collect();
    let set = |options: Vec<(i32, String)>| json!({"id":node.id.0,"setting":"choices","value":options});
    for (index, (number, name)) in options.iter().enumerate() {
        ui.push_id(index, |ui| {
            let label = tr("Stored value");
            crate::properties::caption::caption(ui, label, false);
            let edit = craft_ui::text::NumberField::new(label, Bind::given(Some(f64::from(*number))))
                .fixed_decimals(0)
                .commit_decimals(0)
                .range(f64::from(i32::MIN)..=f64::from(i32::MAX))
                .sizing(Sizing::FillWidth)
                .show(ui)
                .edit
                .events;
            let _ = edit_commit::send(app, &edit, "graph.node.input_setting", |v| {
                let mut updated = options.clone();
                if let Some(n) = v {
                    updated[index].0 = *n as i32;
                }
                set(updated)
            });
            let label = tr("Option label");
            crate::properties::caption::caption(ui, label, false);
            let edit = craft_ui::text::TextField::new(label, Bind::given(name.clone())).sizing(Sizing::FillWidth).show(ui).events;
            let _ = edit_commit::send(app, &edit, "graph.node.input_setting", |v| {
                let mut updated = options.clone();
                updated[index].1.clone_from(v);
                set(updated)
            });
            if ui.add_enabled_ui(options.len() > 1, |ui| Button::new(tr("Remove option")).show(ui).response.clicked()).inner {
                let mut updated = options.clone();
                updated.remove(index);
                app.run("graph.node.input_setting", set(updated));
            }
        });
    }
    if Button::new(tr("Add option")).show(ui).response.clicked() {
        let next = (0..=i32::MAX).find(|v| !input.option_values.contains(v)).unwrap_or(0);
        let mut updated = options;
        updated.push((next, next.to_string()));
        app.run("graph.node.input_setting", set(updated));
    }
}

pub(crate) fn visibility(app: &mut MaterialCraftApp, ui: &mut Ui, node: &Node) {
    let name = tr("Visible if");
    let condition = |node: &Node| node.port_metadata.as_ref().map(|m| m.visible_if.clone()).unwrap_or_default();
    let expression = condition(node);
    let changed = crate::properties::caption::saved_node(app, node.id).is_some_and(|saved| condition(saved) != expression);
    crate::properties::caption::caption(ui, name, changed);
    let unresolved = !expression.is_empty()
        && app.session.graph().is_ok_and(|graph| {
            materialcraft_engine::core::visibility::evaluate(&expression, |id| {
                let stored = graph.inputs.get(id).or_else(|| graph.exposed.iter().find(|input| input.id == id).map(|input| &input.default)).or_else(|| {
                    let port = graph.nodes.iter().find(|n| n.def == "input_value" && materialcraft_engine::eval::identifier(n) == id)?;
                    port.params.get("default")
                })?;
                crate::properties::condition_number(stored)
            })
            .is_none()
        });
    let events = craft_ui::text::TextField::new(name, Bind::given(expression)).sizing(Sizing::FillWidth).show(ui).events;
    if unresolved {
        let _ = craft_ui::notices::Notice::new(
            craft_theme::variant::Tone::Warn,
            tr("The visibility condition could not be evaluated. Check the expression and its input names."),
        )
        .show(ui);
    }
    if node.def == "output" {
        let _ = edit_commit::send(app, &events, "graph.node.output_settings", |v| json!({"id":node.id.0,"visibleIf":v}));
    } else {
        let _ = edit_commit::send(app, &events, "graph.node.input_setting", |v| json!({"id":node.id.0,"setting":"visibleIf","value":v}));
    }
}
