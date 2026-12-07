//! Why the machine stopped.
//!
//! Mirrors rune's `VmHalt`: returning, running out of budget, yielding and
//! awaiting are different outcomes, and a driver has to tell them apart. The
//! old VM conflated all of them into a single `Option<Value>`, which is why it
//! could not grow call frames or async.

use hola_bytecode::inst::{Address, Output};
use hola_bytecode::value::Value;

use crate::awaited::Awaited;

/// The reason the machine stopped.
#[derive(Debug)]
pub enum VmHalt {
    /// The machine ran out of call frames, returning the value at the address.
    Exited(Option<Address>),
    /// The machine ran out of execution budget.
    Limited,
    /// The machine was asked to stop (`Vm::cancel`).
    ///
    /// This is a different outcome from [`VmHalt::Limited`] even though both
    /// stop the machine: a budget is deterministic and a cancellation is not,
    /// and a host reports them differently (a warning per page vs a request
    /// which went away).
    Cancelled,
    /// The machine yielded a value, and the given output is where the value a
    /// resume supplies will be stored.
    Yielded(Value, Output),
    /// The machine is waiting on a future or a select.
    Awaited(Awaited),
}

impl VmHalt {
    /// Test if this halt means the machine is finished.
    pub fn is_exited(&self) -> bool {
        matches!(self, VmHalt::Exited(..))
    }
}
