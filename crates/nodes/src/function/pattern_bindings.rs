use super::{PatternShader, ProgramCode, lanes, shader_type};
use materialcraft_core::{Value, ValueType};
use std::{collections::BTreeMap, fmt::Write};

/// Function calls inherit reads, but only executed assignments determine free wire presence.
#[derive(Default)]
pub(super) struct PatternBindings {
    pub arguments: BTreeMap<String, (String, ValueType, bool)>,
    pub writes: BTreeMap<String, (String, ValueType)>,
    inherited: BTreeMap<String, Vec<String>>,
    formals: BTreeMap<String, (String, ValueType)>,
    assigned: BTreeMap<String, Vec<String>>,
}

impl PatternBindings {
    pub fn child(&self) -> Self {
        let mut child = Self { inherited: self.inherited.clone(), formals: self.formals.clone(), assigned: self.assigned.clone(), ..Self::default() };
        for (name, (parameter, kind, _)) in &self.arguments {
            child.formals.insert(name.clone(), (parameter.clone(), *kind));
            child.inherited.remove(name);
        }
        for (name, (variable, _)) in &self.writes {
            child.assigned.entry(name.clone()).or_default().push(format!("{variable}.kind != 0u"));
            if !self.arguments.contains_key(name) {
                child.inherited.entry(name.clone()).or_default().push(variable.clone());
            }
        }
        child
    }

    pub fn declare(&mut self, program: &ProgramCode, prefix: &str, output: &mut String) -> Option<()> {
        // Match declaration order in pattern::variables, including exported writes
        let mut work = vec![program.instructions.iter()];
        while let Some(instructions) = work.last_mut() {
            let Some(op) = instructions.next() else {
                work.pop();
                continue;
            };
            if let ("set", Some(Value::Text(name))) = (op.definition.id, &op.value) {
                let kind = ValueType::from_code(op.type_code)?;
                let variable = format!("{prefix}_local{}", self.writes.len());
                self.writes.entry(name.clone()).or_insert((variable, kind)).1 = kind;
            }
            if let Some(call) = op.call.as_ref().filter(|call| call.exports) {
                work.push(call.program.instructions.iter());
            }
        }
        for (variable, _) in self.writes.values() {
            writeln!(output, "var<private> {variable}: PatternValue;").ok()?;
        }
        Some(())
    }

    pub fn defined(&self, name: &str, fallback: String) -> String {
        if let Some((_, _, connected)) = self.arguments.get(name) {
            return connected.to_string();
        }
        let mut conditions = self.assigned.get(name).cloned().unwrap_or_default();
        if let Some((variable, _)) = self.writes.get(name) {
            conditions.push(format!("{variable}.kind != 0u"));
        }
        conditions.push(fallback);
        conditions.join(" || ")
    }

    pub fn read(&self, output: &mut String, name: &str, kind: ValueType, fallback: String) -> Option<String> {
        if let Some((parameter, ty, _)) = self.arguments.get(name) {
            return convert(parameter, *ty, kind);
        }
        let fallback = if let Some((parameter, ty)) = self.formals.get(name) { convert(parameter, *ty, kind)? } else { fallback };
        let variables = self.writes.get(name).map(|(variable, _)| variable).into_iter().chain(self.inherited.get(name).into_iter().flatten().rev());
        let mut conditional = false;
        for variable in variables {
            if !conditional {
                writeln!(output, "    var resolved: {};", shader_type(kind)).ok()?;
                conditional = true;
            }

            // Only the most recent binding participates in type checking
            let words = format!("pattern_words({variable}, {}u)", kind as u32);
            writeln!(output, "    if {variable}.kind != 0u {{ resolved = {}; }} else", unpack(kind, &words)).ok()?;
        }
        if conditional {
            writeln!(output, "    {{ resolved = {fallback}; }}").ok()?;
            Some("resolved".into())
        } else {
            Some(fallback)
        }
    }

    pub fn assign(&self, output: &mut String, name: &str, kind: ValueType) -> Option<()> {
        let (variable, _) = self.writes.get(name)?;
        if name.is_empty() || name.starts_with('$') {
            writeln!(output, "    invalid = true;").ok()?;
        }
        writeln!(output, "    {variable} = PatternValue({}, {}u);", pack(kind, "a0"), kind as u32).ok()?;
        Some(())
    }
}

pub(super) fn pack(kind: ValueType, value: &str) -> String {
    let bits = if matches!(kind, ValueType::Boolean | ValueType::String) {
        format!("u32({value})")
    } else {
        let ty = match lanes(kind) {
            1 => "u32".into(),
            n => format!("vec{n}u"),
        };
        format!("bitcast<{ty}>({value})")
    };
    let padding = ", 0u".repeat(4 - lanes(kind));
    format!("vec4u({bits}{padding})")
}

pub(super) fn unpack(kind: ValueType, bits: &str) -> String {
    let suffix = ["", ".x", ".xy", ".xyz", ""][lanes(kind)];
    let words = format!("{bits}{suffix}");
    match kind {
        ValueType::Boolean => format!("({words} != 0u)"),
        ValueType::String => words,
        _ => format!("bitcast<{}>({words})", shader_type(kind)),
    }
}

fn convert(value: &str, from: ValueType, to: ValueType) -> Option<String> {
    match (from, to) {
        (a, b) if a == b => Some(value.into()),
        (ValueType::Integer, ValueType::Boolean) => Some(format!("({value} != 0)")),
        _ => None,
    }
}

impl PatternShader {
    pub fn declare_scopes<'a>(&mut self, declarations: impl Iterator<Item = &'a BTreeMap<String, ValueType>>, depth: u32, bound_draw: bool) -> Option<()> {
        self.source.push_str(include_str!("pattern_math.wgsl"));
        self.bound_draw = bound_draw;
        for names in declarations {
            for name in names.keys() {
                let slot = self.scopes.len();
                self.scopes.entry(name.clone()).or_insert(slot);
            }
        }
        let count = self.scopes.len();
        if count == 0 {
            self.source.push_str("fn resume_scopes() {}\n");
            return Some(());
        }

        // Each name has a head, then one link and one packed value per depth
        let stride = 1 + (usize::try_from(depth).ok()? + 1) * 2;
        let size = count.checked_mul(stride)?;
        self.scope_bytes = size.checked_mul(16)?;
        writeln!(self.scope_fields, "locals: array<vec4u, {size}>,").ok()?;
        writeln!(self.source, "const LOCAL_COUNT = {count}u;\nconst LOCAL_STRIDE = {stride}u;").ok()?;
        self.source.push_str(include_str!("pattern_scope.wgsl"));
        Some(())
    }

    pub fn binding(&self, name: &str, modes: bool) -> Option<String> {
        let slot = self.scopes.get(name)?;
        Some(format!("(scope_index({slot}u) {} 0u)", if modes { "==" } else { "!=" }))
    }

    /// A property that references only missing user values becomes dynamic inside their declaring scope.
    pub fn runtime_selector(&self, program: &ProgramCode, published: &BTreeMap<String, Value>) -> Option<String> {
        if !program.uses_fixed_image_slot(published) {
            return Some("true".into());
        }
        if program.output_is_literal() {
            return None;
        }

        let conditions = program
            .instructions
            .iter()
            .filter_map(|op| match &op.value {
                Some(Value::Text(name)) if !op.literal && op.definition.id.starts_with("get_") => self.binding(name, false),
                _ => None,
            })
            .collect::<Vec<_>>();
        (!conditions.is_empty()).then(|| conditions.join(" || "))
    }

    // A shadowing write or an untaken branch can leave an invalid published getter unevaluated
    pub(super) fn missing_value(&self, name: &str, kind: ValueType) -> String {
        let missing = self.binding(name, true).unwrap_or_else(|| "true".into());
        unpack(kind, &format!("missing_value({missing})"))
    }

    pub(super) fn scoped_value(&self, name: &str, kind: ValueType, modes: bool, seed: bool, fallback: String) -> String {
        let Some(slot) = self.scopes.get(name) else { return fallback };
        let ty = shader_type(kind);
        if modes {
            return format!("select({fallback}, {ty}(), scope_index({slot}u) != 0u)");
        }

        let value = unpack(kind, &format!("scope_read({slot}u, {}u, {seed})", kind as u32));
        format!("select({fallback}, {value}, scope_index({slot}u) != 0u)")
    }

    pub(super) fn begin_property(&self, bindings: &PatternBindings, output: &mut String) -> Option<()> {
        for (name, (_, kind)) in &bindings.writes {
            let slot = self.scopes.get(name)?;
            let undefined = self.bound_draw && matches!(kind, ValueType::Float | ValueType::Float2 | ValueType::Float3);
            writeln!(output, "    scope_enter({slot}u, {}u, {undefined});", *kind as u32).ok()?;
        }
        Some(())
    }

    pub(super) fn finish_property(&self, bindings: &PatternBindings, output: &mut String) -> Option<()> {
        for (name, (variable, _)) in &bindings.writes {
            let slot = self.scopes.get(name)?;
            writeln!(output, "    if {variable}.kind != 0u {{ scope_write({slot}u, {variable}.kind, {variable}.words); }}").ok()?;
        }
        Some(())
    }
}
