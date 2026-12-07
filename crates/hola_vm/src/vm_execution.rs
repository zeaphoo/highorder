//! Driving a machine which can suspend.
//!
//! Mirrors rune's `VmExecution`/`VmResume`/`VmOutcome`: a machine is driven by
//! polling, and each poll returns the reason it stopped (`Complete`, `Yielded`,
//! `Limited`, or "still awaiting"). A synchronous host polls once and reports an
//! error if the machine is awaiting (`VmExecution::complete`); a future-aware
//! host awaits `resume()`.
//!
//! `VmExecution` owns the machine so that a future can take it over (see
//! [`crate::future::Future::take_unstarted_vm`]).

use std::future::Future as StdFuture;
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use hola_bytecode::error::{HaltedInfo, VmError, VmErrorKind};
use hola_bytecode::inst::{Address, Output};
use hola_bytecode::value::Value;

use crate::awaited::Awaited;
use crate::vm::{Vm, VmHalt};
use crate::vm_diagnostics::VmDiagnostics;

/// A waker which does nothing, for driving synchronously.
static NOOP_WAKER_VTABLE: RawWakerVTable = RawWakerVTable::new(
    |_| RawWaker::new(std::ptr::null(), &NOOP_WAKER_VTABLE),
    |_| {},
    |_| {},
    |_| {},
);

fn noop_waker() -> Waker {
    // SAFETY: the vtable implements every operation as a no-op over a null
    // pointer, which is exactly what a waker that never wakes anything is.
    unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &NOOP_WAKER_VTABLE)) }
}

/// Where an execution is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    /// Not started, or ready to run again.
    Initial,
    /// Stopped at a `yield`; the value a resume supplies goes into this output.
    Suspended(Output),
    /// Exited, with the address of the returned value.
    Exited(Option<Address>),
}

/// An execution: a machine plus where it got to.
pub struct VmExecution<T> {
    vm: Option<T>,
    state: ExecutionState,
}

impl<T> VmExecution<T> {
    /// Construct an execution over a machine.
    pub fn new(vm: T) -> Self {
        Self {
            vm: Some(vm),
            state: ExecutionState::Initial,
        }
    }

    /// The machine.
    ///
    /// # Panics
    ///
    /// Panics if the machine was taken over by a future (see
    /// [`crate::future::Future::take_unstarted_vm`]).
    #[inline]
    pub fn vm(&self) -> &T {
        self.vm
            .as_ref()
            .expect("the machine was taken over by a future")
    }

    /// The machine, mutably.
    #[inline]
    pub fn vm_mut(&mut self) -> &mut T {
        self.vm
            .as_mut()
            .expect("the machine was taken over by a future")
    }

    /// Test if the machine is still owned by this execution.
    #[inline]
    pub fn has_vm(&self) -> bool {
        self.vm.is_some()
    }

    /// Take the machine out, if the execution has not started.
    pub(crate) fn take_vm(&mut self) -> Option<T> {
        if self.state != ExecutionState::Initial {
            return None;
        }

        self.vm.take()
    }

    /// Where the execution is.
    #[inline]
    pub fn state(&self) -> ExecutionState {
        self.state
    }
}

impl VmExecution<Vm> {
    /// Resume the machine.
    pub fn resume(&mut self) -> VmResume<'_, 'static> {
        VmResume {
            execution: self,
            diagnostics: None,
            init: Some(Value::unit()),
            awaited: None,
        }
    }

    /// Drive the execution synchronously, returning the value it produced.
    ///
    /// Errors with [`HaltedInfo::Awaited`] if the machine needs a future to be
    /// polled — that is what [`VmExecution::resume`] is for.
    pub fn complete(mut self) -> Result<Value, VmError> {
        match self.resume().complete()? {
            VmOutcome::Complete(value) => Ok(value),
            VmOutcome::Yielded(..) => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Yielded,
            })),
            VmOutcome::Limited => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Limited,
            })),
            VmOutcome::Cancelled => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Cancelled,
            })),
        }
    }

    /// Drive the execution to completion asynchronously.
    pub async fn async_complete(mut self) -> Result<Value, VmError> {
        self.resume().await?.into_complete()
    }
}

impl VmExecution<&mut Vm> {
    /// Convert into an execution which owns its machine.
    pub fn into_owned(self) -> VmExecution<Vm> {
        let VmExecution { vm, state } = self;
        let vm = vm.expect("the machine was taken over by a future");
        let stack = std::mem::take(vm.stack_mut());

        let owned = Vm::new(vm.context().clone(), vm.unit().clone())
            .with_stack(stack)
            .with_globals(vm.globals().clone());

        VmExecution {
            vm: Some(owned),
            state,
        }
    }
}

/// The outcome of one `resume`.
#[derive(Debug)]
#[non_exhaustive]
pub enum VmOutcome {
    /// The machine returned a value.
    Complete(Value),
    /// The machine yielded a value.
    Yielded(Value),
    /// The machine ran out of budget.
    Limited,
    /// The machine was asked to stop by its host.
    Cancelled,
}

impl VmOutcome {
    /// Convert into the value the machine returned.
    pub fn into_complete(self) -> Result<Value, VmError> {
        match self {
            VmOutcome::Complete(value) => Ok(value),
            VmOutcome::Yielded(..) => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Yielded,
            })),
            VmOutcome::Limited => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Limited,
            })),
            VmOutcome::Cancelled => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Cancelled,
            })),
        }
    }

    /// Convert into a generator state.
    pub fn into_generator_state(self) -> Result<GeneratorState, VmError> {
        match self {
            VmOutcome::Complete(value) => Ok(GeneratorState::Complete(value)),
            VmOutcome::Yielded(value) => Ok(GeneratorState::Yielded(value)),
            VmOutcome::Limited => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Limited,
            })),
            VmOutcome::Cancelled => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Cancelled,
            })),
        }
    }
}

/// One step of a generator.
#[derive(Debug, Clone, PartialEq)]
pub enum GeneratorState {
    /// The generator yielded a value.
    Yielded(Value),
    /// The generator returned.
    Complete(Value),
}

/// A machine being resumed.
pub struct VmResume<'this, 'diag> {
    execution: &'this mut VmExecution<Vm>,
    diagnostics: Option<&'diag mut dyn VmDiagnostics>,
    init: Option<Value>,
    awaited: Option<Awaited>,
}

impl<'this, 'diag> VmResume<'this, 'diag> {
    /// Supply the value a suspended generator resumes with.
    #[must_use]
    pub fn with_value(mut self, value: Value) -> Self {
        self.init = Some(value);
        self
    }

    /// Associate diagnostics with this resume.
    ///
    /// The borrow is tied to the returned resume, not to the original one, so
    /// diagnostics can be borrowed for exactly as long as the drive takes.
    #[must_use]
    pub fn with_diagnostics<'a>(
        self,
        diagnostics: &'a mut dyn VmDiagnostics,
    ) -> VmResume<'this, 'a> {
        VmResume {
            execution: self.execution,
            diagnostics: Some(diagnostics),
            init: self.init,
            awaited: self.awaited,
        }
    }

    /// Drive the machine synchronously.
    pub fn complete(self) -> Result<VmOutcome, VmError> {
        let mut this = self;
        let waker = noop_waker();
        let mut cx = Context::from_waker(&waker);

        match Pin::new(&mut this).poll(&mut cx) {
            Poll::Ready(result) => result,
            Poll::Pending => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Awaited,
            })),
        }
    }
}

impl<'this, 'diag> StdFuture for VmResume<'this, 'diag> {
    type Output = Result<VmOutcome, VmError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: `VmResume` is never moved out of the pin — it is polled in
        // place and dropped in place. The same pattern rune uses; the safe
        // `get_mut` cannot be used because the struct borrows two independent
        // lifetimes.
        let this = unsafe { Pin::get_unchecked_mut(self) };

        poll_resume(
            this.execution,
            &mut this.init,
            &mut this.awaited,
            &mut this.diagnostics,
            cx,
        )
    }
}

fn poll_resume(
    execution: &mut VmExecution<Vm>,
    init: &mut Option<Value>,
    awaited: &mut Option<Awaited>,
    diagnostics: &mut Option<&mut dyn VmDiagnostics>,
    cx: &mut Context<'_>,
) -> Poll<Result<VmOutcome, VmError>> {
    loop {
        // Progress the operation the machine is waiting on, if any.
        if let Some(mut operation) = awaited.take() {
            match Pin::new(&mut operation).poll(cx, execution.vm_mut()) {
                Poll::Ready(Ok(())) => {}
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Pending => {
                    *awaited = Some(operation);
                    return Poll::Pending;
                }
            }
        }

        match execution.state {
            ExecutionState::Initial => {}
            ExecutionState::Suspended(out) => {
                let value = init.take().unwrap_or_else(Value::unit);

                if let Err(error) = execution.vm_mut().store(out, value) {
                    return Poll::Ready(Err(error));
                }

                execution.state = ExecutionState::Initial;
            }
            ExecutionState::Exited(_) => {
                return Poll::Ready(Err(VmError::new(VmErrorKind::Halted {
                    halt: HaltedInfo::Awaited,
                })))
            }
        }

        let halt = match execution.vm_mut().run_with(diagnostics) {
            Ok(halt) => halt,
            Err(error) => return Poll::Ready(Err(error)),
        };

        match halt {
            VmHalt::Exited(addr) => {
                execution.state = ExecutionState::Exited(addr);

                let value = match addr {
                    Some(addr) => execution.vm_mut().stack().at(addr).clone(),
                    None => Value::unit(),
                };

                return Poll::Ready(Ok(VmOutcome::Complete(value)));
            }
            VmHalt::Limited => {
                execution.state = ExecutionState::Exited(None);
                return Poll::Ready(Ok(VmOutcome::Limited));
            }
            VmHalt::Cancelled => {
                execution.state = ExecutionState::Exited(None);
                return Poll::Ready(Ok(VmOutcome::Cancelled));
            }
            VmHalt::Yielded(value, out) => {
                execution.state = ExecutionState::Suspended(out);
                return Poll::Ready(Ok(VmOutcome::Yielded(value)));
            }
            VmHalt::Awaited(operation) => {
                *awaited = Some(operation);
                continue;
            }
        }
    }
}
