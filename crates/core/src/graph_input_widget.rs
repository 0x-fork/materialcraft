use serde::{Deserialize, Serialize};

use crate::{ExposedParameter, ParameterEditor, Value, ValueType};

/// The editor declared for an input type, with its ordered SBS options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphInputWidget {
    pub value_type: ValueType,
    pub name: String,
    pub options: Vec<(String, String)>,
}

impl GraphInputWidget {
    pub fn editors(value_type: ValueType) -> &'static [(&'static str, &'static str)] {
        match value_type {
            ValueType::Float => &[("slider", "Slider"), ("angle", "Angle"), ("color", "Grayscale"), ("functionbutton", "Function")],
            ValueType::Boolean => &[("buttons", "Toggle"), ("enumbuttons", "Button group"), ("functionbutton", "Function")],
            ValueType::String => &[("text", "Text"), ("functionbutton", "Function")],
            ValueType::Float2 => &[("slider", "Slider"), ("position", "Position"), ("reverseposition", "Transform offset"), ("functionbutton", "Function")],
            ValueType::Float3 => &[("slider", "Slider"), ("color", "RGB color"), ("functionbutton", "Function")],
            ValueType::Float4 => &[
                ("slider", "Slider"),
                ("transformation", "Inverse transform"),
                ("straighttransform", "Forward transform"),
                ("color", "RGBA color"),
                ("functionbutton", "Function"),
            ],
            ValueType::Integer => &[("slider", "Slider"), ("enumbuttons", "Button group"), ("dropdownlist", "Drop down list"), ("functionbutton", "Function")],
            ValueType::Integer2 => &[("slider", "Slider"), ("sizepow2", "Power-of-two size"), ("functionbutton", "Function")],
            ValueType::Integer3 | ValueType::Integer4 => &[("slider", "Slider"), ("functionbutton", "Function")],
        }
    }

    pub fn for_type(value_type: ValueType) -> Self {
        let name = match value_type {
            ValueType::Boolean => "buttons",
            ValueType::String => "text",
            _ => "slider",
        };
        Self { value_type, name: name.into(), options: Vec::new() }
    }

    /// Construct a new editor declaration and its reset value when the author changes editors.
    pub fn select(&mut self, name: String) -> Value {
        self.options.clear();
        self.name = name;
        let mut initial = self.value_type.default_value();
        if self.value_type == ValueType::Float && self.name != "angle" {
            initial = Value::Float(1.0);
        }
        match self.name.as_str() {
            "angle" => self.set_option("valueInterpretation", "angle".into()),
            "functionbutton" => self.set_option("valueInterpretation", "functor".into()),
            "color" => {
                self.set_option("valueInterpretation", "color".into());
                self.set_option("clamp", "1".into());
            }
            "transformation" | "straighttransform" => {
                initial = Value::Float4([1.0, 0.0, 0.0, 1.0]);
                self.set_option("valueInterpretation", "matrix".into());
            }
            "buttons" | "enumbuttons" if self.value_type == ValueType::Boolean => {
                self.set_option("label0", "False".into());
                self.set_option("label1", "True".into());
            }
            "dropdownlist" | "enumbuttons" => self.set_option("parameters", "0;0;0".into()),
            _ => {}
        }
        if matches!(self.name.as_str(), "slider" | "angle" | "color" | "sizepow2") {
            let integer = matches!(self.value_type, ValueType::Integer | ValueType::Integer2 | ValueType::Integer3 | ValueType::Integer4);
            self.set_option("min", "0".into());
            self.set_option("max", if self.name == "sizepow2" { "12" } else { "1" }.into());
            if self.name != "color" {
                self.set_option("clamp", "0".into());
            }
            if self.name == "slider" {
                self.set_option("step", if integer { "1" } else { "0.01" }.into());
            }
        }
        self.set_option("default", String::new());
        initial
    }

    pub fn set_option(&mut self, name: &str, value: String) {
        if let Some((_, existing)) = self.options.iter_mut().find(|(key, _)| key == name) {
            *existing = value;
        } else {
            self.options.push((name.into(), value));
        }
    }

    /// Enforce an authored clamp on the stored scalar or on each vector component.
    pub fn clamp_default(&self, value: &mut Value) {
        let Some(input) = self.parameter("", value).filter(|input| input.clamp) else { return };
        let (low, high) = (input.min.min(input.max), input.max.max(input.min));
        let floats = |xs: &mut [f32]| xs.iter_mut().for_each(|v| *v = v.clamp(low, high));
        let min = low.ceil() as i32;
        let max = (high.floor() as i32).max(min);
        let ints = |xs: &mut [i32]| xs.iter_mut().for_each(|v| *v = (*v).clamp(min, max));
        match value {
            Value::Float(x) => floats(std::slice::from_mut(x)),
            Value::Float2(xs) => floats(xs),
            Value::Float3(xs) => floats(xs),
            Value::Float4(xs) => floats(xs),
            Value::Int(x) => ints(std::slice::from_mut(x)),
            Value::Int2(xs) => ints(xs),
            Value::Int3(xs) => ints(xs),
            Value::Int4(xs) => ints(xs),
            _ => {}
        }
    }

    pub fn interprets_color(&self) -> bool {
        self.name == "color" || self.options.iter().any(|(name, value)| name == "valueInterpretation" && value == "color")
    }

    /// Interpret the declared control without changing the value type carried by a wire.
    pub fn parameter(&self, id: &str, value: &Value) -> Option<ExposedParameter> {
        if ValueType::of(value) != Some(self.value_type) {
            return None;
        }
        let mut input = ExposedParameter::new(id, value.clone());
        self.configure(&mut input);
        input.widget = Some(Box::new(self.clone()));
        Some(input)
    }

    pub fn configure(&self, input: &mut ExposedParameter) {
        for (name, text) in &self.options {
            let number = || text.trim_start().split(|ch: char| ch == ';' || ch.is_whitespace()).next()?.parse::<f32>().ok().filter(|v| v.is_finite());
            match name.as_str() {
                "min" => input.min = number().unwrap_or(input.min),
                "max" => input.max = number().unwrap_or(input.max),
                "clamp" => input.clamp = number().is_some_and(|v| v != 0.0),
                "step" => input.step = number().filter(|step| *step > 0.0),
                "parameters" if matches!(self.name.as_str(), "dropdownlist" | "enumbuttons") => {
                    let mut parts = text.split(';').skip(1);
                    let mut values = Vec::new();
                    let mut labels = Vec::new();
                    while let (Some(value), Some(label)) = (parts.next(), parts.next()) {
                        let Ok(value) = value.parse::<i32>() else {
                            values.clear();
                            labels.clear();
                            break;
                        };
                        values.push(value);
                        labels.push(label.to_owned());
                    }
                    input.option_values = values;
                    input.options = labels;
                }
                _ => {}
            }
        }
        let editor = match self.name.as_str() {
            "slider" if self.interprets_color() && matches!(input.default, Value::Color(_) | Value::Float3(_) | Value::Float4(_)) => ParameterEditor::Color,
            "slider" => ParameterEditor::Slider,
            "angle" => ParameterEditor::Angle,
            "functionbutton" => ParameterEditor::Function,
            "inputfield" => ParameterEditor::Input,
            "color" => ParameterEditor::Color,
            "dropdownlist" | "enumbuttons" if matches!(input.default, Value::Int(_)) => ParameterEditor::Dropdown,
            "buttons" => ParameterEditor::Toggle,
            "text" => ParameterEditor::Text,
            _ => return,
        };
        input.editor = (input.editor_choices().contains(&editor) && ParameterEditor::for_value(&input.default) != editor).then_some(editor);
    }
}
