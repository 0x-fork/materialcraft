use super::{EvaluationContext, FunctionScope, Program, ProgramCache, ProgramKey, value_type};
use craft_texture::Kind;
use materialcraft_core::{FunctionGraph, OutputFormat, Value, ValueType};
use std::{
    collections::BTreeMap,
    fmt::Write,
    sync::{Arc, LazyLock, RwLock},
};

#[path = "gpu_program.rs"]
mod gpu_program;
use gpu_program::GpuProgram;

#[path = "gpu_binding_step.rs"]
mod gpu_binding_step;
use gpu_binding_step::Step;

#[derive(Clone, PartialEq, Eq)]
pub enum GpuFunctionBinding {
    Image(usize),
    Value(String),
}

#[derive(Clone, Copy)]
pub enum GpuFunctionOutput {
    Value,
    Image { size: [u32; 2], kind: Kind, format: OutputFormat },
}

pub struct GpuFunction {
    pub source: String,
    pub uniforms: Vec<[f32; 4]>,
    pub bindings: Vec<GpuFunctionBinding>,
    pub kind: ValueType,
    pub magnitude: f32,
}

fn lanes(kind: ValueType) -> Option<usize> {
    Some(match kind {
        ValueType::Float => 1,
        ValueType::Float2 => 2,
        ValueType::Float3 => 3,
        ValueType::Float4 => 4,
        _ => return None,
    })
}

fn suffix(kind: ValueType) -> Option<&'static str> {
    Some(match kind {
        ValueType::Boolean | ValueType::Float => ".x",
        ValueType::Float2 => ".xy",
        ValueType::Float3 => ".xyz",
        ValueType::Float4 => "",
        _ => return None,
    })
}

impl GpuProgram {
    fn uniform(&mut self) -> usize {
        self.uniforms += 1;
        self.uniforms
    }

    fn binding(&mut self, binding: GpuFunctionBinding) -> Option<(usize, bool)> {
        if let Some(slot) = self.bindings.iter().position(|existing| existing == &binding) {
            return Some((slot, false));
        }
        let slot = self.bindings.len();
        self.bindings.push(binding);
        writeln!(self.source, "@group(0) @binding({}) var<storage, read> input_{slot}: array<u32>;", slot + 3).ok()?;
        Some((slot, true))
    }

    fn image(&mut self, index: usize) -> Option<(usize, bool)> {
        let (slot, new) = self.binding(GpuFunctionBinding::Image(index))?;
        if new {
            let param = self.uniform();
            writeln!(
                self.source,
                "fn load_{slot}(p: vec2i) -> vec4f {{
    let settings = parameters[{param}];
    let i = u32(p.y * i32(settings.x) + p.x);
    if settings.z == 0.0 {{
        return vec4f(vec3f(bitcast<f32>(input_{slot}[i])), 1.0);
    }}
    let rg = input_{slot}[2u * i];
    let ba = input_{slot}[2u * i + 1u];
    return vec4f(unorm16[rg & 65535u], unorm16[rg >> 16u], unorm16[ba & 65535u], unorm16[ba >> 16u]);
}}
fn sample_{slot}(uv: vec2f, mode: u32, scale: vec2f) -> vec4f {{
    let size = parameters[{param}].xy;
    let x = value_axis(uv.x, size.x, mode);
    let y = value_axis(uv.y, size.y, mode);
    let a = value_levels(load_{slot}(vec2i(vec2f(x.x, y.x))), scale.x);
    if (mode & 1u) == 0u {{ return value_from_levels(a, scale); }}
    let b = value_levels(load_{slot}(vec2i(vec2f(x.y, y.x))), scale.x);
    let c = value_levels(load_{slot}(vec2i(vec2f(x.x, y.y))), scale.x);
    let d = value_levels(load_{slot}(vec2i(vec2f(x.y, y.y))), scale.x);
    let top = value_lerp(a, b, x.z);
    let bottom = value_lerp(c, d, x.z);
    return value_from_levels(value_lerp(top, bottom, y.z), scale);
}}"
            )
            .ok()?;
        }
        Some((slot, new))
    }
}

/// Compile the pure floating-point portion of a value function or a pixel function consuming
/// device values. Image sampling here follows the value sampler's full-precision fractions.
pub fn compile_gpu_function(
    graph: &FunctionGraph,
    seed: u32,
    literal_inputs: &[String],
    frame: &EvaluationContext<'_>,
    images: &[Option<([u32; 2], Kind)>],
    resident: &BTreeMap<&str, (ValueType, f32)>,
    pixel_color: Option<bool>,
) -> Option<GpuFunction> {
    let value_scope = frame.scope == FunctionScope::ValueProcessor;
    let program: Program = super::compile::compile_program(graph, seed, literal_inputs, (!value_scope).then_some(frame)).ok()?;
    const GPU_PROGRAM_BYTES: usize = 4 * 1024 * 1024;
    static CACHE: LazyLock<RwLock<ProgramCache<GpuProgram>>> = LazyLock::new(|| RwLock::new(ProgramCache::new(GPU_PROGRAM_BYTES)));

    let key = GpuProgram::key(&program, value_scope, images, resident, pixel_color);
    let cached = key.as_ref().and_then(|key| CACHE.read().ok()?.get(key));
    if let Some(compiled) = cached {
        return compiled.bind(&program, frame, images, resident);
    }

    let compiled = build(&program, value_scope, images, resident, pixel_color)?;
    let shader = compiled.bind(&program, frame, images, resident)?;
    if let Some(key) = key
        && let Ok(mut cache) = CACHE.write()
    {
        let bytes = compiled.cache_bytes();
        cache.insert(key, Arc::new(compiled), bytes);
    }
    Some(shader)
}

fn build(
    program: &Program,
    value_scope: bool,
    images: &[Option<([u32; 2], Kind)>],
    resident: &BTreeMap<&str, (ValueType, f32)>,
    pixel_color: Option<bool>,
) -> Option<GpuProgram> {
    #[cfg(test)]
    COMPILES.with(|count| count.set(count.get() + 1));

    let kind = ValueType::from_code(program.output_type())?;
    lanes(kind)?;
    let mut shader = GpuProgram { source: String::new(), uniforms: 0, bindings: Vec::new(), kind, steps: Vec::with_capacity(program.instructions.len()) };
    let mut registers = Vec::with_capacity(program.instructions.len());
    let mut body = String::new();
    for (index, op) in program.instructions.iter().enumerate() {
        if op.call.is_some()
            || !op.control_registers.is_empty()
            || !value_scope && (op.pixel_product_sum.is_some() || op.pixel_interval.is_some() || op.reciprocal_factor.is_some())
        {
            return None;
        }
        let kind = ValueType::from_code(op.type_code)?;
        let name = match &op.value {
            Some(Value::Text(name)) => name.as_str(),
            _ => "",
        };
        let id = op.definition.id;
        let inputs = op.inputs.iter().map(|&i| registers.get(i).copied()).collect::<Option<Vec<_>>>()?;
        let read = |slot: usize| Some(format!("r{}", op.inputs.get(slot)?));
        let (expression, step) = if id.starts_with("get_")
            && let Some(&(input_kind, _)) = resident.get(name)
        {
            if kind != input_kind {
                return None;
            }
            let (slot, _) = shader.binding(GpuFunctionBinding::Value(name.into()))?;
            (format!("bitcast<vec4f>(vec4u(input_{slot}[0], input_{slot}[1], input_{slot}[2], input_{slot}[3])){}", suffix(kind)?), Step::Resident(slot))
        } else if id == "get_float2" && name == "$pos" && !value_scope {
            ("pos".into(), Step::Position)
        } else if id.starts_with("const_") || id.starts_with("get_") {
            let slot = shader.uniform();
            let expression = format!("parameters[{slot}]{}", suffix(kind)?);
            (if kind == ValueType::Boolean { format!("{expression} != 0.0") } else { expression }, Step::Uniform)
        } else if matches!(id, "samplelum" | "samplecol") && value_scope && matches!(inputs.as_slice(), [ValueType::Float2]) {
            let settings = op.value.as_ref().map(value_type::integers).transpose().ok()?.unwrap_or([0; 4]);
            let image = usize::try_from(settings[0]).ok()?;
            let (_, image_kind) = images.get(image).copied().flatten()?;
            let (slot, dimensions) = shader.image(image)?;
            let step = Step::Sample { image, dimensions };
            let mode = match settings[1] {
                0 => 2,
                2 => 0,
                3 => 1,
                _ => 3,
            };
            let param = shader.uniform();
            let sample = format!("sample_{slot}({}, {mode}u, parameters[{param}].xy)", read(0)?);
            if id == "samplecol" {
                (sample, step)
            } else if image_kind == Kind::Gray {
                (format!("{sample}.x"), step)
            } else {
                (format!("value_gray({sample})"), step)
            }
        } else {
            expression(id, op.value.as_ref(), kind, &inputs, read, op.literal)?
        };
        registers.push(kind);
        shader.steps.push(step);
        writeln!(body, "    let r{index} = {expression};").ok()?;
    }
    // A CPU-only expression has no GPU dependency and can stay on the ordinary evaluator.
    if shader.bindings.is_empty() {
        return None;
    }
    let result = format!("r{}", program.output);
    let packed = match (pixel_color, lanes(kind)?) {
        (None, 1) => format!("vec4f({result}, 0.0, 0.0, 0.0)"),
        (None, 2) => format!("vec4f({result}, 0.0, 0.0)"),
        (None, 3) => format!("vec4f({result}, 0.0)"),
        (Some(true), 1) => format!("vec4f(vec3f({result}), 1.0)"),
        (Some(true), 2) => format!("vec4f({result}, 0.0, 1.0)"),
        (Some(true), 3) => format!("vec4f({result}, 1.0)"),
        (Some(false), 1) => format!("vec4f({result}, 0.0, 0.0, 0.0)"),
        (Some(false), 2 | 3) => format!("vec4f({result}.x, 0.0, 0.0, 0.0)"),
        (Some(false), 4) => format!("vec4f(fma({result}.z, 0.33333334, fma({result}.x, 0.33333334, {result}.y * 0.33333334)), 0.0, 0.0, 0.0)"),
        (_, 4) => result,
        _ => return None,
    };
    shader.source.push_str(include_str!("value_sampler.wgsl"));
    writeln!(shader.source, "fn evaluate_function(pos: vec2f) -> vec4f {{\n{body}    return {packed};\n}}").ok()?;
    Some(shader)
}

fn expression(
    id: &str,
    setting: Option<&Value>,
    kind: ValueType,
    inputs: &[ValueType],
    read: impl Fn(usize) -> Option<String>,
    literal: bool,
) -> Option<(String, Step)> {
    use ValueType::{Boolean, Float};
    let [a, rest @ ..] = inputs else { return None };
    let x = read(0)?;
    let result = match (id, rest) {
        ("passthrough", []) if *a == kind => (x, Step::Forward),
        ("abs" | "neg", []) if *a == kind && lanes(kind).is_some() => (if id == "abs" { format!("abs({x})") } else { format!("-{x}") }, Step::Forward),
        ("add" | "sub" | "mul" | "mulscalar", [b]) if *a == kind && (*b == kind || id == "mulscalar" && *b == Float) => {
            let count = lanes(kind)?;
            let y = read(1)?;
            let operator = match id {
                "add" => "+",
                "sub" => "-",
                _ => "*",
            };
            let convert = |name: &str, count| if literal { name.to_owned() } else { format!("value_flush{count}({name})") };
            let rhs_lanes = lanes(*b)?;
            let arithmetic = format!("{} {operator} {}", convert(&x, count), convert(&y, rhs_lanes));
            (convert(&format!("({arithmetic})"), count), Step::Arithmetic { multiply: operator == "*" })
        }
        ("min" | "max", [b]) if kind == *a && kind == *b && lanes(kind).is_some() => (format!("{id}({x}, {})", read(1)?), Step::Maximum(0, 1)),
        ("swizzle1" | "swizzle2" | "swizzle3" | "swizzle4", []) => {
            let setting = value_type::integers(setting?).ok()?;
            let width = lanes(kind)?;
            let source_width = lanes(*a)?;
            let components = setting
                .into_iter()
                .take(width)
                .map(|component| {
                    let component = usize::try_from(component).ok()?;
                    if component >= 4 {
                        return None;
                    }
                    Some(if component >= source_width {
                        "0.0".into()
                    } else if source_width == 1 {
                        x.clone()
                    } else {
                        format!("{x}.{}", "xyzw".chars().nth(component)?)
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            let swizzle = if width == 1 { components.first()?.clone() } else { format!("vec{width}f({})", components.join(", ")) };
            (swizzle, Step::Forward)
        }
        ("vector2" | "vector3" | "vector4", [b]) if lanes(*a)? + lanes(*b)? == lanes(kind)? => {
            (format!("vec{}f({x}, {})", lanes(kind)?, read(1)?), Step::Maximum(0, 1))
        }
        ("ifelse", [b, c]) if *a == Boolean && *b == kind && *c == kind => (format!("select({}, {}, {x})", read(2)?, read(1)?), Step::Maximum(1, 2)),
        ("gt" | "gteq" | "lr" | "lreq" | "eq" | "noteq", [b]) if *a == Float && *b == Float && kind == Boolean => {
            let operator = match id {
                "gt" => ">",
                "gteq" => ">=",
                "lr" => "<",
                "lreq" => "<=",
                "eq" => "==",
                _ => "!=",
            };
            (format!("{x} {operator} {}", read(1)?), Step::Boolean)
        }
        ("and" | "or", [b]) if *a == Boolean && *b == Boolean && kind == Boolean => {
            (format!("{x} {} {}", if id == "and" { "&&" } else { "||" }, read(1)?), Step::Boolean)
        }
        ("not", []) if *a == Boolean && kind == Boolean => (format!("!{x}"), Step::Boolean),
        _ => return None,
    };
    Some(result)
}

#[cfg(test)]
thread_local! {
    static COMPILES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[path = "gpu_function.test.rs"]
mod tests;
