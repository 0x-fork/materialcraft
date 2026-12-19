use super::xml::{child_element, child_value, children_named, format_float, xml_escape};
use materialcraft_core::{ExposedParameter, GraphInputWidget, ParameterEditor, Value, ValueType};
use roxmltree::Node;
use std::fmt::Write;

pub(super) fn read(element: Node<'_, '_>, input: &mut ExposedParameter) {
    input.description = child_element(element, "attributes").and_then(|attributes| child_value(attributes, "description")).unwrap_or("").into();
    let Some(widget) = child_element(element, "defaultWidget") else {
        return;
    };

    let name = child_value(widget, "name").unwrap_or("");
    let mut color = name == "color";
    for option in child_element(widget, "options").into_iter().flat_map(|options| children_named(options, "option")) {
        let text = child_value(option, "value").unwrap_or("");
        let number = text.split([' ', ';']).next().and_then(|value| value.parse::<f32>().ok()).filter(|value| value.is_finite());
        match child_value(option, "name").unwrap_or("") {
            "clamp" => input.clamp = number.is_some_and(|value| value != 0.0),
            "step" => input.step = number.filter(|step| *step > 0.0),
            "valueInterpretation" if text == "color" => color = true,
            "parameters" if name == "dropdownlist" => {
                let mut parts = text.split(';').skip(1);
                let mut values = Vec::new();
                while let (Some(value), Some(label)) = (parts.next(), parts.next()) {
                    let Ok(value) = value.parse::<i32>() else {
                        input.options.clear();
                        values.clear();
                        break;
                    };

                    values.push(value);
                    input.options.push(label.into());
                }

                // Values 0, 1, 2, … are the model's enum; other lists keep their stored values
                if values.iter().enumerate().any(|(index, value)| usize::try_from(*value).ok() != Some(index)) {
                    input.option_values = values;
                }
            }
            _ => {}
        }
    }
    if name == "dropdownlist"
        && !input.options.is_empty()
        && input.option_values.is_empty()
        && let Some(value) = input.default.as_i32()
    {
        input.default = Value::Enum(value.max(0) as u32);
    }
    if color && matches!(input.default, Value::Float4(_)) {
        // Color defaults use the same displayed-to-linear conversion as node colors
        if let Some(value) = child_element(element, "materialcraftDefault")
            .or_else(|| child_element(element, "defaultValue"))
            .and_then(super::sbs_value::sbs_constant)
            .and_then(|value| super::sbs_value::to_param_value(&Value::Color([0.0; 4]), &value, 0))
        {
            input.default = value;
        }
    }

    let editor = match name {
        "slider" => Some(ParameterEditor::Slider),
        "inputfield" => Some(ParameterEditor::Input),
        "color" => Some(ParameterEditor::Color),
        "dropdownlist" => Some(ParameterEditor::Dropdown),
        "buttons" => Some(ParameterEditor::Toggle),
        "text" => Some(ParameterEditor::Text),
        _ => None,
    };
    input.editor = editor.filter(|editor| *editor != ParameterEditor::for_value(&input.default) && input.editor_choices().contains(editor));
}

pub(super) fn write(out: &mut String, input: &ExposedParameter, stored: &Value) {
    let name = match input.editor() {
        ParameterEditor::Slider => "slider",
        ParameterEditor::Input => "inputfield",
        ParameterEditor::Color => "color",
        ParameterEditor::Dropdown => "dropdownlist",
        ParameterEditor::Toggle => "buttons",
        ParameterEditor::Text => "text",
    };
    let _ = write!(out, "<defaultWidget><name v=\"{name}\"/><options>");
    for (name, value) in [("min", format_float(input.min)), ("max", format_float(input.max)), ("clamp", u8::from(input.clamp).to_string())] {
        option(out, name, &value);
    }
    if matches!(input.default, Value::Color(_)) {
        option(out, "valueInterpretation", "color");
    }
    if let Some(step) = input.step {
        option(out, "step", &format_float(step));
    }
    if !input.options.is_empty() {
        let default = stored.as_i32().unwrap_or(0);
        let mut values = input.option_values.iter().position(|value| *value == default).map_or_else(|| default.to_string(), |index| index.to_string());
        for (index, label) in input.options.iter().enumerate() {
            let value = input.option_values.get(index).copied().map_or(index as i64, i64::from);
            let _ = write!(values, ";{value};{label}");
        }
        option(out, "parameters", &values);
    }
    out.push_str("</options></defaultWidget>");
}

fn option(out: &mut String, name: &str, value: &str) {
    let _ = write!(out, "<option><name v=\"{}\"/><value v=\"{}\"/></option>", xml_escape(name), xml_escape(value));
}

pub(super) fn read_connectable(input: Node, value_type: ValueType) -> Option<GraphInputWidget> {
    let widget = child_element(input, "defaultWidget")?;
    let name = child_value(widget, "name").filter(|name| !name.is_empty())?.to_owned();
    let options = child_element(widget, "options")
        .into_iter()
        .flat_map(|options| children_named(options, "option"))
        .filter_map(|entry| Some((child_value(entry, "name")?.to_owned(), child_value(entry, "value")?.to_owned())))
        .collect();
    Some(GraphInputWidget { value_type, name, options })
}

pub(super) fn write_connectable(out: &mut String, widget: Option<&GraphInputWidget>, value: &Value) {
    if let Some(widget) = widget.filter(|widget| Some(widget.value_type) == ValueType::of(value)) {
        let _ = write!(out, "<defaultWidget><name v=\"{}\"/><options>", xml_escape(&widget.name));
        for (name, value) in &widget.options {
            option(out, name, value);
        }
        out.push_str("</options></defaultWidget>");
    } else {
        out.push_str("<defaultWidget><name v=\"\"/><options/></defaultWidget>");
    }
}
