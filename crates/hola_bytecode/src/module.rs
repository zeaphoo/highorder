use crate::opcode::OpCode;
use crate::value::Value;

/// A compiled bytecode module: constants plus instructions.
#[derive(Debug, Clone, Default)]
pub struct Module {
    /// Constant pool.
    pub constants: Vec<Value>,
    /// Instruction sequence.
    pub instructions: Vec<OpCode>,
}

impl Module {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a constant and return its index.
    pub fn add_constant(&mut self, value: Value) -> usize {
        let index = self.constants.len();
        self.constants.push(value);
        index
    }

    /// Append an instruction.
    pub fn add_instruction(&mut self, opcode: OpCode) {
        self.instructions.push(opcode);
    }

    pub fn get_constant(&self, index: usize) -> Option<&Value> {
        self.constants.get(index)
    }

    pub fn get_instruction(&self, index: usize) -> Option<&OpCode> {
        self.instructions.get(index)
    }
}

/// Historical alias. New code should use [`Module`] to avoid confusion with
/// Hola's `Program` entry object.
pub type Program = Module;
