//! The editor of one exposed graph input's value: a framework control per value type. The control's edit events go
//! to the caller's `send`, which decides the command, the commit-only route or the draft they reach.

use super::parameter::{from_picked, to_picked};
use craft_behavior::value::EditEvents;
use craft_color_ui::ui::ColorPopover;
use craft_ui::choice::Checkbox;
use craft_ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
use craft_ui::display::Text;
use craft_ui::form::SliderField;
use craft_ui::layout_components::Stack;
use craft_ui::pickers::Select;
use craft_ui::runtime::env::Label;
use craft_ui::text::NumberField;
use egui::Ui;
use materialcraft_engine::core::{ExposedParameter, ParameterEditor, Value};
use std::ops::RangeInclusive;

/// The captions of a vector's components, in index order.
const AXES: [&str; 4] = ["X", "Y", "Z", "W"];

/// One control per exposed input value; its edits, as whole values, go to `send` once when there are any. The
/// description is the tooltip of the whole editor.
pub(super) fn input_editor(
    app: &mut crate::MaterialCraftApp,
    ui: &mut Ui,
    exposed: &ExposedParameter,
    current: &Value,
    send: impl FnOnce(&mut crate::MaterialCraftApp, &EditEvents<Value>),
) {
    let label = Label::from(if exposed.label.is_empty() { exposed.id.clone() } else { exposed.label.clone() });
    let stack = Stack::new().id_salt(exposed.id.as_str());
    let stack = if exposed.description.is_empty() { stack } else { stack.tooltip(exposed.description.clone()) };
    let events = stack.show(ui, |ui, _| edit(ui, exposed, current, &label)).inner.unwrap_or_default();
    if !events.is_empty() {
        send(app, &events);
    }
}

fn edit(ui: &mut Ui, exposed: &ExposedParameter, current: &Value, label: &Label) -> EditEvents<Value> {
    if exposed.editor() == ParameterEditor::Input {
        Text::new(label.clone()).show(ui);
        return numeric_fields(ui, exposed, current);
    }

    if exposed.editor() == ParameterEditor::Color
        && let Some(value) = current.as_vec4().filter(|_| matches!(current, Value::Float3(_) | Value::Float4(_)))
    {
        Text::new(label.clone()).show(ui);
        let events = ColorPopover::new(label.clone(), Bind::given(to_picked([value[0], value[1], value[2], 1.0]))).show(ui).events;
        let four = matches!(current, Value::Float4(_));
        return events.map(|picked| {
            let [r, g, b] = from_picked(&picked);
            if four { Value::Float4([r, g, b, value[3]]) } else { Value::Float3([r, g, b]) }
        });
    }

    match current {
        Value::Float(value) => slider(exposed, label.as_str(), f64::from(*value)).show(ui).edit.events.map(|shown| Value::Float(shown as f32)),
        Value::Int(value) => slider(exposed, label.as_str(), f64::from(*value)).show(ui).edit.events.map(|shown| Value::Int(shown.round() as i32)),
        Value::Bool(value) => Checkbox::new(Bind::given(*value)).label(label.clone()).show(ui).events.map(Value::Bool),
        Value::Enum(selected) => {
            // The options are the input author's words, shown as they are.
            let entries: Vec<Entry<u32>> = exposed.options.iter().enumerate().map(|(index, option)| Entry::new(index as u32, option.clone())).collect();
            Select::new(label.clone(), Bind::given(*selected), &entries).show(ui).events.map(Value::Enum)
        }
        Value::Color(color) => {
            Text::new(label.clone()).show(ui);
            let color = *color;
            let events = ColorPopover::new(label.clone(), Bind::given(to_picked(color))).show(ui).events;
            events.map(|picked| {
                let [r, g, b] = from_picked(&picked);
                Value::Color([r, g, b, color[3]])
            })
        }
        other => {
            Text::new(label.clone()).show(ui);
            numeric_fields(ui, exposed, other)
        }
    }
}

/// The track and typed range of a number: the limits the input author set, with a limit that is not a number
/// replaced by `0.0` or `1.0` (the framework asserts finite bounds). With clamp off the track widens to hold the
/// value and typing is unbounded, as the field's own range holds typed values.
fn ranges(exposed: &ExposedParameter, value: f64) -> (RangeInclusive<f64>, Option<RangeInclusive<f64>>) {
    let finite = |limit: f32, fallback: f64| if limit.is_finite() { f64::from(limit) } else { fallback };
    let (min, max) = (finite(exposed.min, 0.0), finite(exposed.max, 1.0));
    if exposed.clamp {
        return (min..=max, None);
    }
    // Reversed limits are ordered here so that widening keeps a track.
    let (low, high) = (min.min(max), min.max(max));
    (low.min(value)..=high.max(value), Some(f64::MIN..=f64::MAX))
}

/// A slider field named `name` for one number of `exposed`, moving and snapping typed values by its step.
// No `typed_decimals`: it stops typed values snapping to the step, and the step is the grid typed values land on.
fn slider<'a>(exposed: &ExposedParameter, name: &str, value: f64) -> SliderField<'a> {
    let (track, typed) = ranges(exposed, value);
    let field = SliderField::new(name.to_owned(), Bind::given(value), track).step(f64::from(exposed.step()));
    match typed {
        Some(typed) => field.typed_range(typed),
        None => field,
    }
}

/// The numbers of `value` and whether they are integers; `None` for a value that is not a number or a vector of them.
fn split(value: &Value) -> Option<(Vec<f64>, bool)> {
    let floats = |values: &[f32]| Some((values.iter().map(|&number| f64::from(number)).collect(), false));
    let ints = |values: &[i32]| Some((values.iter().map(|&number| f64::from(number)).collect(), true));
    match value {
        Value::Float(number) => floats(&[*number]),
        Value::Float2(values) => floats(values),
        Value::Float3(values) => floats(values),
        Value::Float4(values) | Value::Color(values) => floats(values),
        Value::Int(number) => ints(&[*number]),
        Value::Int2(values) => ints(values),
        Value::Int3(values) => ints(values),
        Value::Int4(values) => ints(values),
        _ => None,
    }
}

/// `value` with number `index` set to `number`, rounded for an integer.
// PLAN: the same mapping is `value_editor::with_component` (shell-w12, private); share it when that file exposes it.
fn with_number(value: &Value, index: usize, number: f64) -> Value {
    let mut value = value.clone();
    match &mut value {
        Value::Float(target) => *target = number as f32,
        Value::Float2(values) => values[index] = number as f32,
        Value::Float3(values) => values[index] = number as f32,
        Value::Float4(values) | Value::Color(values) => values[index] = number as f32,
        Value::Int(target) => *target = number.round() as i32,
        Value::Int2(values) => values[index] = number.round() as i32,
        Value::Int3(values) => values[index] = number.round() as i32,
        Value::Int4(values) => values[index] = number.round() as i32,
        _ => {}
    }
    value
}

/// One field per number of `value`, each edit carrying the whole value; a value that is no number goes to the
/// function value editor.
fn numeric_fields(ui: &mut Ui, exposed: &ExposedParameter, value: &Value) -> EditEvents<Value> {
    let Some((numbers, integer)) = split(value) else { return crate::value_editor::show(ui, value) };
    let names: &[&'static str] = if numbers.len() == 1 { &["Value"] } else { &AXES[..numbers.len()] };
    let mut events = EditEvents::new();
    for (index, (number, name)) in numbers.into_iter().zip(names.iter().copied()).enumerate() {
        events.extend(number_field(ui, exposed, name, number, integer).map(|typed| with_number(value, index, typed)));
    }
    events
}

/// A number field named `name`, or a slider field when the input's editor is a slider.
fn number_field(ui: &mut Ui, exposed: &ExposedParameter, name: &'static str, number: f64, integer: bool) -> EditEvents<f64> {
    if exposed.editor() == ParameterEditor::Slider {
        return slider(exposed, name, number).show(ui).edit.events;
    }
    let (track, _) = ranges(exposed, number);
    let field = NumberField::new(name, Bind::given(Some(number)));
    let field = if integer { field.scrub_step(f64::from(exposed.step())).fixed_decimals(0).commit_decimals(0) } else { field.step(f64::from(exposed.step())) };
    // The range holds typed values only when the input clamps.
    let field = if exposed.clamp { field.range(track) } else { field };
    field.show(ui).edit.events.map(|typed| typed.unwrap_or(number))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MaterialCraftApp, state::UiState};
    use egui_kittest::{
        Harness,
        kittest::{By, NodeT as _, Queryable},
    };
    use serde_json::json;

    /// An app to send edits through, and the value the editor shows.
    struct State {
        app: MaterialCraftApp,
        value: Value,
    }

    #[test]
    fn exposed_sliders_apply_step_and_allow_values_outside_soft_limits() {
        for (clamp, expected) in [(false, 1.5), (true, 1.0)] {
            let input: ExposedParameter = serde_json::from_value(json!({
                "id": "amount", "label": "Amount", "default": {"t": "float", "v": 0.5},
                "min": 0.0, "max": 1.0, "step": 0.25, "clamp": clamp
            }))
            .unwrap();
            let state = State { app: MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default()), value: Value::Float(0.5) };
            let mut harness = Harness::builder()
                .with_step_dt(1.0 / 60.0)
                .with_context_setup(|ctx| {
                    MaterialCraftApp::install_runtime(ctx, None).expect("runtime");
                })
                .build_ui_state(
                    |ui, state: &mut State| {
                        let State { app, value } = state;
                        let shown = value.clone();
                        input_editor(app, ui, &input, &shown, |_, events| {
                            for event in events.iter() {
                                event.apply(value);
                            }
                        });
                    },
                    state,
                );
            harness.run();

            let field = harness
                .get_all(By::new().label("Amount"))
                .find(|node| matches!(node.accesskit_node().role(), egui::accesskit::Role::TextInput | egui::accesskit::Role::SpinButton))
                .expect("the slider's number field");
            field.click();
            harness.run();
            harness.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::A]);
            harness.event(egui::Event::Text("1.38".into()));
            harness.key_press(egui::Key::Enter);
            harness.run();

            assert_eq!(harness.state().value, Value::Float(expected), "clamp={clamp}");
        }
    }
}
