//! Inline pure, straight-line scalar calls in a node property. Each argument
//! remains a register in the caller's shader. No intermediate value is read back.
use super::{BTreeMap, EvaluationContext, GpuBindingStep, GpuFunction, Program, Value, ValueType, Write, expression};
use crate::function::{ProgramCode, SystemVariable, operation};

#[derive(Clone, Copy)]
struct Register {
    index: usize,
    kind: ValueType,
    magnitude: f32,
    // A definite absolute value is required for divisors
    exact: bool,
}

pub(super) fn lower(program: &Program, frame: &EvaluationContext<'_>) -> Option<GpuFunction> {
    if program.output_type() != ValueType::Float as u32 || !program.instructions.iter().any(|op| op.call.is_some()) {
        return None;
    }

    let mut shader = GpuFunction {
        source: [include_str!("value_sampler.wgsl"), include_str!("uniform_math.wgsl"), "fn evaluate_function(pos: vec2f) -> vec4f {\n"].concat(),
        uniforms: Vec::new(),
        bindings: Vec::new(),
        kind: ValueType::Float,
        magnitude: 0.0,
        reads_graph_parameter: program.reads_graph_parameter(frame.variables),
    };
    let output = emit(program, frame, &BTreeMap::new(), &mut shader, &mut 0, 0)?;
    shader.magnitude = output.magnitude;
    writeln!(shader.source, "    return vec4f(r{}, 0.0, 0.0, 0.0);\n}}", output.index).ok()?;
    Some(shader)
}

fn emit(
    code: &ProgramCode,
    frame: &EvaluationContext<'_>,
    arguments: &BTreeMap<String, Register>,
    shader: &mut GpuFunction,
    count: &mut usize,
    depth: usize,
) -> Option<Register> {
    const MAX_OPS: usize = 256;
    const MAX_DEPTH: usize = 8;
    if depth > MAX_DEPTH || code.instructions.len() > MAX_OPS.checked_sub(*count)? {
        return None;
    }

    let mut registers: Vec<Register> = Vec::with_capacity(code.instructions.len());
    for op in &code.instructions {
        if !op.control_registers.is_empty() || *count >= MAX_OPS {
            return None;
        }

        let kind = ValueType::from_code(op.type_code)?;
        let inputs = op.inputs.iter().map(|&i| registers.get(i).copied()).collect::<Option<Vec<_>>>()?;
        let index = *count;
        *count += 1;
        if let Some(call) = &op.call {
            if call.exports || call.inputs.len() != inputs.len() {
                return None;
            }

            // Only wired arguments can shadow a getter. Decline unwired defaults
            // and free names, whose values depend on the caller's variable frame
            let locals = call.inputs.iter().cloned().zip(inputs).collect();
            let result = emit(&call.program, frame, &locals, shader, count, depth + 1)?;
            if result.kind != kind {
                return None;
            }
            registers.push(result);
            continue;
        }

        let id = op.definition.id;
        let (source, magnitude, exact) = if id.starts_with("get_") && depth > 0 {
            let Some(Value::Text(name)) = &op.value else { return None };
            let argument = *arguments.get(name)?;
            if argument.kind != kind || SystemVariable::named(name).is_some() {
                return None;
            }
            registers.push(argument);
            continue;
        } else if matches!(id, "get_float1" | "const_float1" | "get_integer1" | "const_int1") {
            let value = operation::evaluate(op, &[], &mut BTreeMap::new(), &mut Default::default(), frame, None, None).ok()?;
            let component = match value {
                Value::Float(value) if value.is_finite() && !value.is_subnormal() => value,
                Value::Int(value) if (0..=1 << f32::MANTISSA_DIGITS).contains(&value) => value as f32,
                _ => return None,
            };
            shader.uniforms.push([component, 0.0, 0.0, 0.0]);
            let read = format!("parameters[{}].x", shader.uniforms.len());
            (if kind == ValueType::Integer { format!("i32({read})") } else { read }, component.abs(), true)
        } else {
            arithmetic(id, op.value.as_ref(), kind, &inputs, op.literal)?
        };
        if !magnitude.is_finite() || magnitude.is_subnormal() {
            return None;
        }
        writeln!(shader.source, "    let r{index} = {source};").ok()?;
        registers.push(Register { index, kind, magnitude, exact });
    }
    registers.get(code.output).copied()
}

fn arithmetic(id: &str, value: Option<&Value>, kind: ValueType, inputs: &[Register], literal: bool) -> Option<(String, f32, bool)> {
    use ValueType::{Float, Float2};
    let read = |slot: usize| Some(format!("r{}", inputs.get(slot)?.index));
    let types = inputs.iter().map(|r| r.kind).collect::<Vec<_>>();
    let x = read(0)?;
    let a = inputs.first()?.magnitude;
    if kind == Float {
        match (id, types.as_slice()) {
            // Integer uniforms are restricted to nonnegative, exactly representable words
            ("tofloat", [ValueType::Integer]) => return Some((format!("f32({x})"), a, true)),
            ("sin" | "cos", [Float]) if !literal => return Some((format!("pattern_trig({x}, {})", id == "cos"), 1.01, false)),
            ("atan2", [Float2]) if !literal => return Some((format!("pattern_atan2({x})"), 4.0, false)),
            ("sqrt", [Float]) if !literal => return Some((format!("select(0.0, sqrt(max(0.0, {x})), {x} >= 1.17549435e-38)"), a.sqrt(), false)),
            ("lerp", [Float, Float, Float]) => {
                let bound = a + (a + inputs[1].magnitude) * inputs[2].magnitude;
                return Some((format!("{x} + pattern_product({} - {x}, {})", read(1)?, read(2)?), bound, false));
            }
            ("div", [Float, Float]) if inputs[1].exact && inputs[1].magnitude > 0.0 => {
                let bound = a / inputs[1].magnitude;
                if literal && (!inputs[0].exact || !bound.is_normal()) {
                    return None;
                }
                return Some((format!("value_flush1(pattern_divide(value_flush1({x}), {}))", read(1)?), bound, inputs[0].exact));
            }
            _ => {}
        }
    }

    if !matches!(kind, Float | Float2) || literal && matches!(id, "add" | "sub") {
        return None;
    }

    let (source, step) = expression(id, value, kind, &types, read, literal)?;
    let (bound, exact) = match step {
        GpuBindingStep::Forward => (a, inputs[0].exact && !id.starts_with("swizzle")),
        GpuBindingStep::Maximum(0, 1) => (a.max(inputs[1].magnitude), false),
        GpuBindingStep::Arithmetic { multiply: false } => (a + inputs[1].magnitude, false),
        GpuBindingStep::Arithmetic { multiply: true } => {
            let product = a * inputs[1].magnitude;
            let known = inputs[0].exact && inputs[1].exact;
            if literal && (!known || product == 0.0 && a != 0.0 && inputs[1].magnitude != 0.0 || product.is_subnormal()) {
                return None;
            }
            (product, known)
        }
        _ => return None,
    };
    Some((source, bound, exact))
}
