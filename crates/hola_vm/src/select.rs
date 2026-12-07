//! `select`: whichever future finishes first.
//!
//! Mirrors rune's `Select`, minus the `FuturesUnordered` dependency: the futures
//! are polled in order, which is the same contract (a `Waker` registered by any
//! of them wakes this task) with a linear scan instead of a ready queue. Fine
//! for the handful of futures a HOLA program selects over; documented as a
//! deviation in `docs/hola/vm-architecture.md` §6.

use std::future::Future as StdFuture;
use std::pin::Pin;
use std::task::{Context, Poll};

use hola_bytecode::error::{HaltedInfo, VmError, VmErrorKind};
use hola_bytecode::value::Value;

use crate::future::Future;

/// A set of futures raced against each other.
pub struct Select {
    futures: Vec<Option<Future>>,
}

impl Select {
    /// Construct a select over the given futures.
    pub fn new(futures: Vec<Future>) -> Self {
        Self {
            futures: futures.into_iter().map(Some).collect(),
        }
    }

    /// The number of futures still racing.
    pub fn len(&self) -> usize {
        self.futures
            .iter()
            .filter(|future| future.is_some())
            .count()
    }

    /// Test if no futures are racing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Poll the futures, returning the index and value of the first to finish.
    pub(crate) fn poll(&mut self, cx: &mut Context<'_>) -> Poll<Result<(usize, Value), VmError>> {
        if self.is_empty() {
            return Poll::Ready(Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Awaited,
            })));
        }

        for (index, slot) in self.futures.iter_mut().enumerate() {
            let Some(future) = slot else {
                continue;
            };

            match Pin::new(future).poll(cx) {
                Poll::Ready(Ok(value)) => {
                    *slot = None;
                    return Poll::Ready(Ok((index, value)));
                }
                Poll::Ready(Err(error)) => {
                    *slot = None;
                    return Poll::Ready(Err(error));
                }
                Poll::Pending => {}
            }
        }

        Poll::Pending
    }
}

impl std::fmt::Debug for Select {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Select").field("len", &self.len()).finish()
    }
}
