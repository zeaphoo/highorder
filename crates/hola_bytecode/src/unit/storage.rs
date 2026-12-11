//! How a [`Unit`](super::Unit) stores its instruction stream.
//!
//! Mirrors rune's `unit/storage.rs`: a [`Storage`] is asked for the instruction
//! at an instruction pointer and, separately, to translate a relative jump
//! offset into an instruction pointer. Two impls exist in rune (`ArrayUnit`,
//! byte-code storage); HOLA ships [`ArrayUnit`] only, but the trait keeps the
//! door open and — more importantly — keeps the VM written against
//! `instruction_at`/`translate` rather than against a `Vec`.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::inst::Inst;

/// Storage for a unit's instruction stream.
pub trait Storage {
    /// Get the instruction at `ip` and its length in instruction slots.
    ///
    /// `Ok(None)` means the instruction pointer is past the end of the stream;
    /// `Err(..)` means it does not point at an instruction boundary.
    fn get(&self, ip: usize) -> Result<Option<(Inst, usize)>, BadInstruction>;

    /// Translate a jump offset into an instruction pointer.
    fn translate(&self, jump: usize) -> Result<usize, BadJump>;

    /// The number of instructions in the stream.
    fn len(&self) -> usize;

    /// Test if the stream is empty.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The unit's instruction stream, stored as a plain array of instructions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArrayUnit {
    instructions: Vec<Inst>,
}

impl ArrayUnit {
    /// Construct an empty instruction stream.
    pub const fn new() -> Self {
        Self {
            instructions: Vec::new(),
        }
    }

    /// Append an instruction.
    pub fn push(&mut self, inst: Inst) {
        self.instructions.push(inst);
    }

    /// Extend with instructions.
    pub fn extend(&mut self, instructions: impl IntoIterator<Item = Inst>) {
        self.instructions.extend(instructions);
    }

    /// Iterate over the instructions with their instruction pointers.
    pub fn iter(&self) -> impl Iterator<Item = (usize, Inst)> + '_ {
        self.instructions.iter().copied().enumerate()
    }

    /// Access the instructions as a slice.
    pub fn instructions(&self) -> &[Inst] {
        &self.instructions
    }

    /// Access the instructions as a slice, mutably.
    pub fn instructions_mut(&mut self) -> &mut [Inst] {
        &mut self.instructions
    }
}

impl From<Vec<Inst>> for ArrayUnit {
    fn from(instructions: Vec<Inst>) -> Self {
        Self { instructions }
    }
}

impl Storage for ArrayUnit {
    #[inline]
    fn get(&self, ip: usize) -> Result<Option<(Inst, usize)>, BadInstruction> {
        let Some(inst) = self.instructions.get(ip) else {
            return Ok(None);
        };

        Ok(Some((*inst, 1)))
    }

    #[inline]
    fn translate(&self, jump: usize) -> Result<usize, BadJump> {
        // Offsets are relative and resolved by the compiler into absolute
        // instruction pointers, so nothing to do here. A byte-code storage
        // would map the offset through its jump table instead.
        Ok(jump)
    }

    #[inline]
    fn len(&self) -> usize {
        self.instructions.len()
    }
}

/// Error raised when an instruction pointer does not point at an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadInstruction {
    /// The offending instruction pointer.
    pub ip: usize,
}

impl fmt::Display for BadInstruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no instruction at instruction pointer {}", self.ip)
    }
}

impl std::error::Error for BadInstruction {}

/// Error raised when a jump offset cannot be translated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadJump {
    /// The offending jump offset.
    pub jump: usize,
}

impl fmt::Display for BadJump {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bad jump offset {}", self.jump)
    }
}

impl std::error::Error for BadJump {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inst::{Address, Kind, Output};

    fn sample() -> ArrayUnit {
        let mut unit = ArrayUnit::new();
        unit.push(Inst::new(Kind::Allocate { size: 2 }));
        unit.push(Inst::new(Kind::Jump { jump: 2 }));
        unit.push(Inst::new(Kind::Return {
            addr: Address::new(0),
        }));
        unit
    }

    #[test]
    fn get_and_len() {
        let unit = sample();
        assert_eq!(unit.len(), 3);
        assert!(!unit.is_empty());

        let (inst, len) = unit.get(1).unwrap().unwrap();
        assert_eq!(len, 1);
        assert_eq!(inst.kind, Kind::Jump { jump: 2 });

        assert!(unit.get(3).unwrap().is_none());
    }

    #[test]
    fn translate_is_identity_for_array_storage() {
        let unit = sample();
        assert_eq!(unit.translate(7).unwrap(), 7);
    }

    #[test]
    fn iterates_in_order() {
        let unit = sample();
        let pcs = unit.iter().map(|(ip, _)| ip).collect::<Vec<_>>();
        assert_eq!(pcs, vec![0, 1, 2]);

        assert_eq!(
            unit.instructions()[2],
            Inst::new(Kind::Return {
                addr: Address::new(0)
            })
        );
        assert_eq!(Output::keep(Address::ZERO).to_string(), "keep(0)");
    }
}
