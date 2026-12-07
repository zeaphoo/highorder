//! Streams: a machine which yields values.
//!
//! Mirrors rune's `Stream`: `next()` resumes the machine until it yields, and
//! returns `None` once it returns. A HOLA `Foreach`-style host object can pull
//! from this without knowing anything about futures.

use hola_bytecode::dismantle::{Dismantle, Handover};
use hola_bytecode::error::{HaltedInfo, VmError, VmErrorKind};
use hola_bytecode::value::Value;

use crate::vm::Vm;
use crate::vm_execution::{VmExecution, VmOutcome};

/// A stream of values produced by a machine.
pub struct Stream {
    execution: Option<VmExecution<Vm>>,
}

impl Stream {
    /// Construct a stream from an unstarted machine.
    pub(crate) fn new(vm: Vm) -> Self {
        Self {
            execution: Some(VmExecution::new(vm)),
        }
    }

    /// Pull the next value.
    pub fn next(&mut self) -> Result<Option<Value>, VmError> {
        let Some(execution) = self.execution.as_mut() else {
            return Ok(None);
        };

        match execution.resume().complete()? {
            VmOutcome::Complete(_) => {
                self.execution = None;
                Ok(None)
            }
            VmOutcome::Yielded(value) => Ok(Some(value)),
            VmOutcome::Limited => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Limited,
            })),
            VmOutcome::Cancelled => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Cancelled,
            })),
        }
    }

    /// Replace the instruction budget of the machine it drives.
    ///
    /// A stream is a machine of its own, so a host which pulls from one needs a
    /// way to bound it; the budget it inherits from the caller is the starting
    /// point, not a guarantee (see the `budget` module).
    pub fn set_budget(&mut self, limit: usize) {
        if let Some(execution) = self.execution.as_mut() {
            execution.vm_mut().set_budget(limit);
        }
    }

    /// Test if the stream has finished.
    pub fn is_done(&self) -> bool {
        self.execution.is_none()
    }
}

impl Iterator for Stream {
    type Item = Result<Value, VmError>;

    fn next(&mut self) -> Option<Self::Item> {
        match Stream::next(self) {
            Ok(Some(value)) => Some(Ok(value)),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        }
    }
}

impl Dismantle for Stream {
    fn dismantle(&mut self, _: &mut Handover<'_>) {
        self.execution = None;
    }
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream")
            .field("is_done", &self.is_done())
            .finish()
    }
}
