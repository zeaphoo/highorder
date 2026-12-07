//! What a halted machine is waiting on.
//!
//! Mirrors rune's `Awaited`: a machine which halted on `await`/`select` hands
//! the future (and where its result goes) to the driver, which polls it and
//! stores the value when it is ready.

use std::future::Future as StdFuture;
use std::pin::Pin;
use std::task::{Context, Poll};

use hola_bytecode::error::VmError;
use hola_bytecode::inst::Output;

use crate::future::Future;
use crate::select::Select;
use crate::vm::Vm;

/// A pending `await` or `select`.
pub enum Awaited {
    /// A single future.
    Future { future: Future, out: Output },
    /// Several futures raced against each other.
    Select { select: Select, out: Output },
}

impl Awaited {
    /// Poll the pending operation, storing its value into the machine on
    /// completion.
    pub(crate) fn poll(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        vm: &mut Vm,
    ) -> Poll<Result<(), VmError>> {
        let this = self.get_mut();

        let (value, out) = match this {
            Awaited::Future { future, out } => match Pin::new(future).poll(cx) {
                Poll::Ready(Ok(value)) => (value, *out),
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Pending => return Poll::Pending,
            },
            Awaited::Select { select, out } => match select.poll(cx) {
                Poll::Ready(Ok((_, value))) => (value, *out),
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Pending => return Poll::Pending,
            },
        };

        vm.store(out, value)?;
        Poll::Ready(Ok(()))
    }
}

impl std::fmt::Debug for Awaited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Awaited::Future { .. } => f.write_str("Awaited::Future"),
            Awaited::Select { select, .. } => {
                f.debug_tuple("Awaited::Select").field(select).finish()
            }
        }
    }
}
