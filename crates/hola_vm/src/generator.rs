//! Generators: a machine which yields values and can be resumed with one.
//!
//! Mirrors rune's `Generator`: `next()` is `resume(unit)`, and `resume(value)`
//! hands the value back to the `yield` expression that suspended the machine.

use hola_bytecode::dismantle::{Dismantle, Handover};
use hola_bytecode::error::{HaltedInfo, VmError, VmErrorKind};
use hola_bytecode::value::Value;

use crate::vm::Vm;
use crate::vm_execution::{GeneratorState, VmExecution, VmOutcome};

/// A generator.
pub struct Generator {
    execution: Option<VmExecution<Vm>>,
}

impl Generator {
    /// Construct a generator from an unstarted machine.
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

    /// Resume the generator with a value.
    pub fn resume(&mut self, value: Value) -> Result<GeneratorState, VmError> {
        let Some(execution) = self.execution.as_mut() else {
            return Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Yielded,
            }));
        };

        let outcome = execution.resume().with_value(value).complete()?;

        match outcome {
            VmOutcome::Complete(value) => {
                self.execution = None;
                Ok(GeneratorState::Complete(value))
            }
            VmOutcome::Yielded(value) => Ok(GeneratorState::Yielded(value)),
            VmOutcome::Limited => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Limited,
            })),
            VmOutcome::Cancelled => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Cancelled,
            })),
        }
    }

    /// Replace the instruction budget of the machine it drives; see
    /// [`Stream::set_budget`](crate::Stream::set_budget).
    pub fn set_budget(&mut self, limit: usize) {
        if let Some(execution) = self.execution.as_mut() {
            execution.vm_mut().set_budget(limit);
        }
    }

    /// Test if the generator has finished.
    pub fn is_done(&self) -> bool {
        self.execution.is_none()
    }
}

impl Dismantle for Generator {
    fn dismantle(&mut self, _: &mut Handover<'_>) {
        self.execution = None;
    }
}

impl std::fmt::Debug for Generator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Generator")
            .field("is_done", &self.is_done())
            .finish()
    }
}
