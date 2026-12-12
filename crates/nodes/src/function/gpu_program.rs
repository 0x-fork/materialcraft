use super::{BTreeMap, EvaluationContext, GpuFunction, GpuFunctionBinding, Kind, OutputFormat, Program, ProgramKey, Step, Value, ValueType, value_type};
use crate::function::operation;

/// Shader and binding layout only. Every dispatch rechecks the bounds that
/// protect image coordinates and arithmetic against non-finite results.
pub(super) struct GpuProgram {
    pub source: String,
    pub uniforms: usize,
    pub bindings: Vec<GpuFunctionBinding>,
    pub kind: ValueType,
    pub steps: Vec<Step>,
}

impl GpuProgram {
    pub fn key(
        program: &Program,
        value_scope: bool,
        images: &[Option<([u32; 2], Kind)>],
        resident: &BTreeMap<&str, (ValueType, f32)>,
        pixel_color: Option<bool>,
    ) -> Option<ProgramKey> {
        let mut key = ProgramKey::shader(program, !value_scope)?;
        key.word(u32::from(value_scope))?;
        key.word(pixel_color.map_or(0, |color| u32::from(color) + 1))?;
        key.length(images.len())?;
        for image in images {
            key.word(image.map_or(0, |(_, kind)| u32::from(kind == Kind::Color) + 1))?;
        }
        key.length(resident.len())?;
        for (name, &(kind, _)) in resident {
            key.text(name)?;
            key.word(kind as u32)?;
        }
        Some(key)
    }

    pub fn cache_bytes(&self) -> usize {
        let names = self
            .bindings
            .iter()
            .map(|binding| match binding {
                GpuFunctionBinding::Image(_) => 0,
                GpuFunctionBinding::Value(name) => name.capacity(),
            })
            .sum::<usize>();
        size_of::<Self>()
            + self.source.capacity()
            + self.bindings.capacity() * size_of::<GpuFunctionBinding>()
            + names
            + self.steps.capacity() * size_of::<Step>()
    }

    pub fn bind(
        &self,
        program: &Program,
        frame: &EvaluationContext<'_>,
        images: &[Option<([u32; 2], Kind)>],
        resident: &BTreeMap<&str, (ValueType, f32)>,
    ) -> Option<GpuFunction> {
        let mut uniforms = Vec::with_capacity(self.uniforms);
        let mut bounds: Vec<f32> = Vec::with_capacity(self.steps.len());
        for (op, &step) in program.instructions.iter().zip(&self.steps) {
            let input = |slot: usize| bounds.get(*op.inputs.get(slot)?).copied();
            let magnitude = match step {
                Step::Position | Step::Boolean => 1.0,
                Step::Resident(slot) => {
                    let GpuFunctionBinding::Value(name) = self.bindings.get(slot)? else { return None };
                    resident.get(name.as_str())?.1
                }
                Step::Uniform => {
                    let value = operation::evaluate(op, &[], &mut BTreeMap::new(), &mut crate::random::FunctionRandom::default(), frame, None, None).ok()?;
                    match value {
                        Value::Bool(value) => {
                            uniforms.push([f32::from(value), 0.0, 0.0, 0.0]);
                            1.0
                        }
                        value => {
                            let components = value_type::floats(&value).ok()?;
                            if components.iter().any(|v| !v.is_finite() || v.is_subnormal()) {
                                return None;
                            }
                            uniforms.push(components);
                            components.into_iter().map(f32::abs).fold(0.0, f32::max)
                        }
                    }
                }
                Step::Sample { image, dimensions } => {
                    let (size, kind) = images.get(image).copied().flatten()?;
                    if input(0)? > f32::MAX / craft_texture::MAX_SIDE as f32 || !size.into_iter().all(u32::is_power_of_two) {
                        return None;
                    }
                    if dimensions {
                        uniforms.push([size[0] as f32, size[1] as f32, f32::from(kind == Kind::Color), 0.0]);
                    }
                    let maximum = match frame.image_formats.get(image) {
                        Some(OutputFormat::U8) => 255.0_f32,
                        Some(OutputFormat::U16) => 65535.0,
                        _ => 0.0,
                    };
                    uniforms.push([maximum, if maximum == 0.0 { 0.0 } else { maximum.recip() }, 0.0, 0.0]);
                    1.000_001
                }
                Step::Forward => input(0)?,
                Step::Maximum(left, right) => input(left)?.max(input(right)?),
                Step::Arithmetic { multiply } => {
                    let bound = if multiply { input(0)? * input(1)? } else { input(0)? + input(1)? };
                    if !bound.is_finite() || !bound.next_up().is_finite() {
                        return None;
                    }
                    bound.next_up()
                }
            };
            bounds.push(magnitude);
        }

        let magnitude = *bounds.get(program.output)?;
        Some(GpuFunction { source: self.source.clone(), uniforms, bindings: self.bindings.clone(), kind: self.kind, magnitude })
    }
}
