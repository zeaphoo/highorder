//! Native functions and the runtime context which holds them.
//!
//! This is HOLA's counterpart of rune's `FunctionHandler` + `RuntimeContext`,
//! and it replaces the old `host.rs` trait. Two things change compared to the
//! old contract:
//!
//! - Functions are keyed by [`Hash`], not by `&str`, so a call site carries a
//!   number rather than a string (see [`crate::inst::Kind::Call`]).
//! - Arguments are a **stack address and a count**, not a copied `&[Value]`, so
//!   passing an object to a host costs nothing.
//!
//! Handlers are plain function pointers: no macros, no `Box<dyn Fn>`, no
//! allocation per registration. A host which needs state (the console, a
//! database handle, …) stores it in the host object and installs handlers
//! which are closures over nothing — see `hola_system::ConsoleHost`.

use std::fmt;
use std::sync::Arc;

use hola_core::{Hash, Map};

use crate::host::HostCtx;
use crate::shared::Shared;

use crate::error::VmError;
use crate::inst::{Address, Output};
use crate::stack::Stack;

/// The body of a native function.
#[derive(Clone)]
enum Call {
    /// A plain function pointer, for functions which need no state.
    Plain(fn(&mut Stack, Address, usize, Output, &dyn HostCtx) -> Result<(), VmError>),
    /// A closure over host state, for functions which do (a console, a client,
    /// …). rune spells these as macros over a stateless handler; HOLA has no
    /// macros, so a stateful handler carries a shared closure instead. See
    /// `docs/hola/vm-architecture.md` §6.
    ///
    /// `Send + Sync` because the context is shared by every execution of an
    /// app, and an execution lives in a `tokio` task.
    Stateful(
        Arc<
            dyn Fn(&mut Stack, Address, usize, Output, &dyn HostCtx) -> Result<(), VmError>
                + Send
                + Sync,
        >,
    ),
}

/// How many arguments a native function accepts.
///
/// Most functions take a fixed number; a few are variadic (`fn.coalesce(...)`
/// takes any number of candidates), which the call site cannot know from the
/// name alone, so the contract has to say "at least one" rather than "one".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arity {
    /// Exactly this many arguments.
    Exact(usize),
    /// At least this many, no upper bound.
    AtLeast(usize),
    /// Between `min` and `max`, inclusive.
    Between { min: usize, max: usize },
}

impl Arity {
    /// Exactly `count` arguments.
    pub const fn exact(count: usize) -> Self {
        Self::Exact(count)
    }

    /// `min` arguments or more.
    pub const fn at_least(min: usize) -> Self {
        Self::AtLeast(min)
    }

    /// Between `min` and `max` arguments, inclusive.
    pub const fn between(min: usize, max: usize) -> Self {
        Self::Between { min, max }
    }

    /// Whether a call with `args` arguments is accepted.
    pub fn accepts(self, args: usize) -> bool {
        match self {
            Self::Exact(count) => args == count,
            Self::AtLeast(min) => args >= min,
            Self::Between { min, max } => (min..=max).contains(&args),
        }
    }

    /// The count, when the arity is a single one.
    ///
    /// A variadic function has no such answer; reflection which needs one
    /// reports `None` rather than a half-truth.
    pub const fn exact_count(self) -> Option<usize> {
        match self {
            Self::Exact(count) => Some(count),
            _ => None,
        }
    }
}

impl From<usize> for Arity {
    fn from(count: usize) -> Self {
        Self::Exact(count)
    }
}

impl fmt::Display for Arity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact(1) => f.write_str("1 argument"),
            Self::Exact(count) => write!(f, "{count} arguments"),
            Self::AtLeast(1) => f.write_str("at least 1 argument"),
            Self::AtLeast(min) => write!(f, "at least {min} arguments"),
            Self::Between { min, max } => write!(f, "between {min} and {max} arguments"),
        }
    }
}

/// A native function.
#[derive(Clone)]
pub struct FunctionHandler {
    name: &'static str,
    arity: Arity,
    call: Call,
}

impl FunctionHandler {
    /// Construct a new stateless handler.
    pub fn new(
        name: &'static str,
        arity: impl Into<Arity>,
        call: fn(&mut Stack, Address, usize, Output, &dyn HostCtx) -> Result<(), VmError>,
    ) -> Self {
        Self {
            name,
            arity: arity.into(),
            call: Call::Plain(call),
        }
    }

    /// Construct a handler which closes over host state.
    ///
    /// The state is shared with the caller, so the host can keep using it while
    /// the machine runs — which is how `hola_system::ConsoleHost` writes to the
    /// console it was handed.
    pub fn with_state<S, F>(
        name: &'static str,
        arity: impl Into<Arity>,
        state: Shared<S>,
        call: F,
    ) -> Self
    where
        S: Send + Sync + 'static,
        F: Fn(&mut S, &mut Stack, Address, usize, Output, &dyn HostCtx) -> Result<(), VmError>
            + Send
            + Sync
            + 'static,
    {
        Self {
            name,
            arity: arity.into(),
            call: Call::Stateful(Arc::new(move |stack, addr, args, out, host| {
                let mut state = state.borrow_mut().map_err(VmError::from)?;
                call(&mut state, stack, addr, args, out, host)
            })),
        }
    }

    /// Construct a handler from a closure which captures what it needs.
    ///
    /// This is what a system object uses when it has to hand part of its state
    /// to a future (a console read which runs on a blocking thread), which
    /// [`FunctionHandler::with_state`] cannot express because it borrows the
    /// state for the length of the call.
    pub fn with_shared<F>(name: &'static str, arity: impl Into<Arity>, call: F) -> Self
    where
        F: Fn(&mut Stack, Address, usize, Output, &dyn HostCtx) -> Result<(), VmError>
            + Send
            + Sync
            + 'static,
    {
        Self {
            name,
            arity: arity.into(),
            call: Call::Stateful(Arc::new(call)),
        }
    }

    /// The name of the function, for diagnostics.
    #[inline]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// How many arguments the function accepts.
    #[inline]
    pub const fn arity(&self) -> Arity {
        self.arity
    }

    /// Call the function.
    ///
    /// `addr` is the frame-relative address of the first argument; the result
    /// is written to `out`.
    pub fn call(
        &self,
        stack: &mut Stack,
        addr: Address,
        args: usize,
        out: Output,
        host: &dyn HostCtx,
    ) -> Result<(), VmError> {
        if !self.arity.accepts(args) {
            return Err(VmError::new(crate::error::VmErrorKind::BadArgumentCount {
                expected: self.arity,
                actual: args,
            }));
        }

        match &self.call {
            Call::Plain(call) => call(stack, addr, args, out, host),
            Call::Stateful(call) => call(stack, addr, args, out, host),
        }
    }
}

/// The native functions available to a unit.
///
/// A context is shared by every VM running against the same host, and can be
/// extended while a VM is running (`Vm::context_mut`).
#[derive(Default)]
pub struct RuntimeContext {
    functions: Map<Hash, FunctionHandler>,
    deprecations: Map<Hash, &'static str>,
}

impl RuntimeContext {
    /// Construct an empty context.
    pub fn new() -> Self {
        Self::default()
    }

    /// Install a function.
    ///
    /// Returns the handler which was registered under the same hash before, if
    /// any.
    pub fn install(&mut self, hash: Hash, handler: FunctionHandler) -> Option<FunctionHandler> {
        self.functions.insert(hash, handler)
    }

    /// Install a function by path, e.g. `["ConsoleOut"]`.
    pub fn function(
        &mut self,
        path: impl hola_core::ToTypeHash,
        handler: FunctionHandler,
    ) -> Option<FunctionHandler> {
        self.install(path.to_type_hash(), handler)
    }

    /// Look up a function.
    #[inline]
    pub fn get(&self, hash: &Hash) -> Option<&FunctionHandler> {
        self.functions.get(hash)
    }

    /// Mark a function as deprecated with the given message.
    pub fn deprecate(&mut self, hash: Hash, message: &'static str) {
        self.deprecations.insert(hash, message);
    }

    /// The deprecation message of a function, if it is deprecated.
    #[inline]
    pub fn deprecation(&self, hash: &Hash) -> Option<&'static str> {
        self.deprecations.get(hash).copied()
    }

    /// The number of installed functions.
    #[inline]
    pub fn len(&self) -> usize {
        self.functions.len()
    }

    /// Test if no functions are installed.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    /// Iterate over the installed functions.
    pub fn functions(&self) -> impl Iterator<Item = (&Hash, &FunctionHandler)> {
        self.functions.iter()
    }
}

impl fmt::Debug for FunctionHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FunctionHandler")
            .field("name", &self.name)
            .field("arity", &self.arity)
            .field("stateful", &matches!(self.call, Call::Stateful(..)))
            .finish()
    }
}

impl fmt::Debug for RuntimeContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeContext")
            .field("functions", &self.functions.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::DetachedHost;
    use crate::value::Value;

    fn echo(
        stack: &mut Stack,
        addr: Address,
        _: usize,
        out: Output,
        _: &dyn HostCtx,
    ) -> Result<(), VmError> {
        let value = stack.at(addr).clone();
        stack.store(out, value)?;
        Ok(())
    }

    #[test]
    fn stateful_handlers_reach_their_state() {
        let state = Shared::new(0i64);

        let mut context = RuntimeContext::new();
        context.function(
            ["Count"],
            FunctionHandler::with_state("Count", 0, state.clone(), |state, stack, _, _, out, _| {
                *state += 1;
                stack.store(out, Value::integer(*state))?;
                Ok(())
            }),
        );

        let handler = context.get(&Hash::type_hash(["Count"])).unwrap();
        let mut stack = Stack::new();
        stack.resize(1).unwrap();

        handler
            .call(
                &mut stack,
                Address::ZERO,
                0,
                Address::ZERO.output(),
                &DetachedHost,
            )
            .unwrap();
        handler
            .call(
                &mut stack,
                Address::ZERO,
                0,
                Address::ZERO.output(),
                &DetachedHost,
            )
            .unwrap();

        assert_eq!(*state.borrow().unwrap(), 2);
        assert_eq!(stack.at(Address::ZERO), &Value::integer(2));
    }

    #[test]
    fn installs_and_looks_up_by_hash() {
        let mut context = RuntimeContext::new();
        let hash = Hash::type_hash(["Echo"]);

        assert!(context.get(&hash).is_none());
        assert!(context
            .function(["Echo"], FunctionHandler::new("Echo", 1, echo))
            .is_none());
        assert_eq!(context.len(), 1);
        assert_eq!(context.get(&hash).unwrap().name(), "Echo");
        assert_eq!(context.get(&hash).unwrap().arity(), Arity::Exact(1));
        assert!(!context.is_empty());
    }

    #[test]
    fn checks_the_argument_count() {
        let mut context = RuntimeContext::new();
        context.function(["Echo"], FunctionHandler::new("Echo", 1, echo));
        let handler = context.get(&Hash::type_hash(["Echo"])).unwrap();

        let mut stack = Stack::new();
        stack.push(Value::integer(1));
        stack.resize(2).unwrap();

        let error = handler
            .call(
                &mut stack,
                Address::ZERO,
                2,
                Address::ZERO.output(),
                &DetachedHost,
            )
            .unwrap_err();
        assert!(error.to_string().contains("expected 1 argument, got 2"));
    }

    #[test]
    fn deprecations() {
        let mut context = RuntimeContext::new();
        let hash = Hash::type_hash(["Old"]);

        assert!(context.deprecation(&hash).is_none());
        context.deprecate(hash, "use New instead");
        assert_eq!(context.deprecation(&hash), Some("use New instead"));
    }
}
