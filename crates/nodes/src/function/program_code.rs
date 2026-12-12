use super::instruction::Instruction;

/// Validated graph with input ids resolved to instruction indices
pub struct ProgramCode {
    pub(super) straight_line_steps: usize,
    pub(crate) instructions: Vec<Instruction>,
    pub(crate) output: usize,
    pub(super) processor_branches: std::collections::BTreeMap<usize, super::branch_inputs::BranchInputs>,
    pub(super) pattern_branches: std::collections::BTreeMap<usize, super::branch_inputs::BranchInputs>,
    pub(super) pattern_components: std::collections::BTreeMap<usize, super::vector::PatternComponent>,
    pub(super) sequence_prefixes: Vec<super::sequence_prefix::Visit>,
    pub(super) loop_sums: std::collections::BTreeMap<usize, super::loop_sum::LoopSum>,
}

impl Drop for ProgramCode {
    fn drop(&mut self) {
        let mut children = Vec::new();
        for op in &mut self.instructions {
            if let Some(call) = op.call.take() {
                children.push(call.program);
            }
        }
        while let Some(mut program) = children.pop() {
            children.extend(program.instructions.iter_mut().filter_map(|op| Some(op.call.take()?.program)));
        }
    }
}

impl ProgramCode {
    /// Estimate expanded storage, including repeated calls. Count large variable
    /// allocations separately and reserve slack for small vectors and tree nodes.
    pub(super) fn cache_bytes(&self) -> usize {
        use materialcraft_core::Value;

        let text = |value: &Value| if let Value::Text(name) = value { name.capacity() } else { 0 };
        let mut bytes = size_of::<Self>();
        let mut pending = vec![self];
        while let Some(program) = pending.pop() {
            bytes += program.instructions.capacity() * size_of::<Instruction>();
            for branch in program.processor_branches.values().chain(program.pattern_branches.values()) {
                bytes += branch.storage_bytes();
            }
            for op in &program.instructions {
                bytes += (op.inputs.capacity() + op.control_registers.capacity()) * size_of::<usize>();
                bytes += op.value.as_ref().map_or(0, text);
                if let Some(call) = &op.call {
                    pending.push(&call.program);
                    bytes += call.assigned_products.capacity() * size_of::<super::assigned_product::Binding>();
                    bytes += call.inputs.capacity() * size_of::<String>() + call.inputs.iter().map(String::capacity).sum::<usize>();
                    for (name, value) in &call.defaults {
                        bytes += size_of::<(String, Value)>() + name.capacity() + text(value);
                    }
                }
            }
        }
        bytes.saturating_mul(2)
    }
}
