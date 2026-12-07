//! Futures.
//!
//! Mirrors rune's `Future`: a value which drives an execution and produces a
//! `Value`. Two backing kinds exist:
//!
//! - an **execution**, which is what calling an `async` bytecode function
//!   produces — the machine has not run yet, so awaiting it can splice it into
//!   the calling machine as a normal call frame
//!   ([`Vm::splice_call`](crate::vm::Vm::splice_call));
//! - a **host future**, for native functions which do their own awaiting
//!   (`async` blocks in the host).
//!
//! There is no `unsafe` here: rune erases the type with pointers to keep the
//! value small, HOLA boxes instead (see `docs/hola/vm-architecture.md` §6).

use std::future::Future as StdFuture;
use std::pin::Pin;
use std::task::{Context, Poll};

use hola_bytecode::error::VmError;
use hola_bytecode::host::HostFuture;
use hola_bytecode::value::Value;

use crate::vm::Vm;
use crate::vm_execution::VmExecution;

/// A future value.
pub struct Future {
    inner: Option<Inner>,
}

enum Inner {
    /// Drives a machine to completion.
    Vm(Box<VmFuture>),
    /// A host future.
    Host(HostFuture),
}


struct VmFuture {
    execution: VmExecution<Vm>,
    started: bool,
}

impl StdFuture for VmFuture {
    type Output = Result<Value, VmError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        this.started = true;

        let mut resume = this.execution.resume();

        match Pin::new(&mut resume).poll(cx) {
            Poll::Ready(Ok(outcome)) => Poll::Ready(outcome.into_complete()),
            Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Future {
    /// Construct a future which drives an execution.
    pub(crate) fn from_execution(execution: VmExecution<Vm>) -> Self {
        Self {
            inner: Some(Inner::Vm(Box::new(VmFuture {
                execution,
                started: false,
            }))),
        }
    }

    /// Construct a future from a host async block.
    pub fn from_host<F>(future: F) -> Self
    where
        F: StdFuture<Output = Result<Value, VmError>> + Send + 'static,
    {
        Self::from_host_future(HostFuture::new(future))
    }

    /// Construct a future from a host future the execution was handed
    /// (`HostCtx::future`), rather than one built here.
    pub fn from_host_future(future: HostFuture) -> Self {
        Self {
            inner: Some(Inner::Host(future)),
        }
    }

    /// Construct a future which is already complete with the given value.
    pub fn from_value(value: Value) -> Self {
        Self::from_host(async move { Ok(value) })
    }

    /// Replace the instruction budget of the machine it drives.
    ///
    /// Does nothing for a host future, which is not driven by a machine.
    pub fn set_budget(&mut self, limit: usize) {
        if let Some(Inner::Vm(future)) = &mut self.inner {
            future.execution.vm_mut().set_budget(limit);
        }
    }

    /// Test if the future has been taken or completed.
    pub fn is_completed(&self) -> bool {
        self.inner.is_none()
    }

    /// Take the machine out of this future, if it drives an execution which has
    /// not run a single instruction.
    ///
    /// The future is left completed, since what it was driving has been handed
    /// over. This is what lets `await` splice an unstarted async call in as an
    /// ordinary call frame instead of driving a nested machine.
    pub(crate) fn take_unstarted_vm(&mut self) -> Option<Vm> {
        let Some(Inner::Vm(future)) = &mut self.inner else {
            return None;
        };

        if future.started {
            return None;
        }

        let vm = future.execution.take_vm()?;
        self.inner = None;
        Some(vm)
    }

    /// Take the future out, leaving this value completed.
    pub(crate) fn take(&mut self) -> Option<Future> {
        self.inner.take().map(|inner| Future { inner: Some(inner) })
    }
}

impl StdFuture for Future {
    type Output = Result<Value, VmError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();

        match &mut this.inner {
            Some(Inner::Vm(future)) => Pin::new(future.as_mut()).poll(cx),
            Some(Inner::Host(future)) => Pin::new(future).poll(cx),
            None => Poll::Ready(Err(VmError::unimplemented("polling a completed future"))),
        }
    }
}

impl Clone for Future {
    /// Cloning a completed future yields another completed future; a live one
    /// cannot be cloned (the same way rune's `Future` cannot).
    fn clone(&self) -> Self {
        match &self.inner {
            Some(Inner::Host(..)) | Some(Inner::Vm(..)) => Self { inner: None },
            None => Self { inner: None },
        }
    }
}

impl hola_bytecode::dismantle::Dismantle for Future {
    fn dismantle(&mut self, _: &mut hola_bytecode::dismantle::Handover<'_>) {
        // Dropping a future drops the machine it drives, which takes the values
        // it holds apart through `Vm`'s own `Drop`.
        self.inner = None;
    }
}

impl std::fmt::Debug for Future {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Future")
            .field("is_completed", &self.is_completed())
            .finish()
    }
}
