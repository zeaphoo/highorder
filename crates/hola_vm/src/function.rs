//! Function values.
//!
//! Mirrors rune's `Function`: a value a program can hold, pass and call. It is
//! either a native handler (from [`RuntimeContext`]) or an offset into the
//! unit's instructions.
//!
//! The closure variant (a function plus its captured environment) is part of
//! migration phase P4; the shape is already here so that `Kind::CallFn` has a
//! single place to dispatch from.

use std::fmt;
use std::sync::Arc;

use hola_bytecode::dismantle::{Dismantle, Handover};
use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::handler::{FunctionHandler, RuntimeContext};
use hola_bytecode::inst::{Address, Output};
use hola_bytecode::unit::{Call, Unit};
use hola_bytecode::value::Value;
use hola_core::Hash;

use crate::globals::Globals;
use crate::isolated::Isolated;
use crate::vm::{Vm, VmHalt};

/// A unit function plus where it came from.
///
/// The origin context/unit/globals are kept so that calling a function value on
/// a machine which does not share them builds a nested machine, exactly like
/// rune's `Function::call_with_vm`.
#[derive(Clone)]
struct FnOffset {
    context: Arc<RuntimeContext>,
    unit: Arc<Unit>,
    globals: Globals,
    offset: usize,
    call: Call,
    args: usize,
}

impl FnOffset {
    /// Test if the machine already runs this function's unit and context.
    fn is_same(&self, vm: &Vm) -> bool {
        vm.is_same(&self.context, &self.unit) && self.globals.is_same(vm.globals())
    }
}

/// What a function value is backed by.
#[derive(Clone)]
enum Inner {
    /// A native function.
    Handler(FunctionHandler),
    /// A function at an instruction offset in a unit.
    Offset(FnOffset),
    /// A function at an instruction offset plus its captured values.
    ///
    /// The captures are handed to the function as one hidden argument after the
    /// declared arguments, which is rune's convention.
    Closure {
        fn_offset: FnOffset,
        environment: std::vec::Vec<Value>,
    },
}

/// A function value.
#[derive(Clone)]
pub struct Function {
    hash: Hash,
    inner: Inner,
}

impl Function {
    /// Construct a function from a native handler.
    pub fn from_handler(handler: FunctionHandler, hash: Hash) -> Self {
        Self {
            hash,
            inner: Inner::Handler(handler),
        }
    }

    /// Construct a function from an instruction offset.
    pub fn from_offset(
        context: Arc<RuntimeContext>,
        unit: Arc<Unit>,
        globals: Globals,
        offset: usize,
        call: Call,
        args: usize,
        hash: Hash,
    ) -> Self {
        Self {
            hash,
            inner: Inner::Offset(FnOffset {
                context,
                unit,
                globals,
                offset,
                call,
                args,
            }),
        }
    }

    /// Construct a closure from an instruction offset and its captures.
    pub fn from_vm_closure(
        context: Arc<RuntimeContext>,
        unit: Arc<Unit>,
        globals: Globals,
        offset: usize,
        call: Call,
        args: usize,
        environment: std::vec::Vec<Value>,
        hash: Hash,
    ) -> Self {
        Self {
            hash,
            inner: Inner::Closure {
                fn_offset: FnOffset {
                    context,
                    unit,
                    globals,
                    offset,
                    call,
                    args,
                },
                environment,
            },
        }
    }

    /// The hash naming the function.
    #[inline]
    pub fn hash(&self) -> Hash {
        self.hash
    }

    /// The calling convention of the function.
    #[inline]
    pub fn call_convention(&self) -> Call {
        match &self.inner {
            Inner::Handler(..) => Call::Immediate,
            Inner::Offset(fn_offset) => fn_offset.call,
            Inner::Closure { fn_offset, .. } => fn_offset.call,
        }
    }

    /// The number of arguments the function takes (its captures excluded).
    ///
    /// A variadic native function has no single number, so this is `None` for
    /// one; the call itself accepts a range (`handler::Arity`).
    #[inline]
    pub fn arity(&self) -> Option<usize> {
        match &self.inner {
            Inner::Handler(handler) => handler.arity().exact_count(),
            Inner::Offset(fn_offset) => Some(fn_offset.args),
            Inner::Closure { fn_offset, .. } => Some(fn_offset.args),
        }
    }

    /// Test if this function captures values.
    #[inline]
    pub fn is_closure(&self) -> bool {
        matches!(self.inner, Inner::Closure { .. })
    }

    /// Call the function from a host.
    ///
    /// This is a **host entry point**, not something a handler may use: it
    /// builds a machine of its own, and a handler runs inside one, so calling
    /// into it from there would nest native frames with no bound. The
    /// capability a handler gets (`HostCtx`, P8.7) does not expose it, and the
    /// machine keeps no ambient depth counter to catch the misuse.
    ///
    /// A value belongs to the unit which created it; a machine which runs a
    /// different unit reports [`VmErrorKind::ForeignFunction`] rather than
    /// building a second machine (`docs/hola/vm-architecture.md` §6 #30).
    pub fn call(&self, args: impl IntoIterator<Item = Value>) -> Result<Value, VmError> {
        let args = args.into_iter().collect::<std::vec::Vec<_>>();

        match &self.inner {
            Inner::Handler(handler) => {
                if !handler.arity().accepts(args.len()) {
                    return Err(VmError::new(VmErrorKind::BadArgumentCount {
                        expected: handler.arity(),
                        actual: args.len(),
                    }));
                }

                let mut stack = hola_bytecode::stack::Stack::new();
                let count = args.len();

                for arg in args {
                    stack.push(arg);
                }

                let out = stack.push(Value::empty());
                // The handler runs outside any machine here, so it is given a
                // host context which reaches nothing (`host::DetachedHost`).
                handler.call(
                    &mut stack,
                    Address::ZERO,
                    count,
                    out.output(),
                    &hola_bytecode::host::DetachedHost,
                )?;

                Ok(stack.at(out).clone())
            }
            Inner::Offset(fn_offset) | Inner::Closure { fn_offset, .. } => {
                if args.len() != fn_offset.args {
                    return Err(VmError::new(VmErrorKind::BadArgumentCount {
                        expected: hola_bytecode::handler::Arity::Exact(fn_offset.args),
                        actual: args.len(),
                    }));
                }

                let environment = match &self.inner {
                    Inner::Closure { environment, .. } => Some(environment.clone()),
                    _ => None,
                };

                let mut vm = Vm::new(fn_offset.context.clone(), fn_offset.unit.clone())
                    .with_globals(fn_offset.globals.clone());

                vm.call_offset(fn_offset.offset, args, environment)
            }
        }
    }

    /// Call the function with the arguments at `addr`, writing the result to
    /// `out`.
    pub(crate) fn call_with_vm(
        &self,
        vm: &mut Vm,
        addr: Address,
        args: usize,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        match &self.inner {
            Inner::Handler(handler) => {
                vm.call_handler_at(handler, addr, args, out)?;
                Ok(None)
            }
            Inner::Offset(fn_offset) => {
                self.call_offset_with_vm(vm, fn_offset, None, addr, args, out)
            }
            Inner::Closure {
                fn_offset,
                environment,
            } => self.call_offset_with_vm(vm, fn_offset, Some(environment), addr, args, out),
        }
    }

    fn call_offset_with_vm(
        &self,
        vm: &mut Vm,
        fn_offset: &FnOffset,
        environment: std::option::Option<&std::vec::Vec<Value>>,
        addr: Address,
        args: usize,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        if args != fn_offset.args {
            return Err(VmError::new(VmErrorKind::BadArgumentCount {
                expected: hola_bytecode::handler::Arity::Exact(fn_offset.args),
                actual: args,
            }));
        }

        // Fast path: the machine already runs this unit and context.
        if fn_offset.is_same(vm) {
            if fn_offset.call != Call::Immediate {
                return Err(VmError::unimplemented(
                    "calling an async/stream/generator function value (P5)",
                ));
            }

            vm.push_call_frame(fn_offset.offset, addr, args, Isolated::None, out)?;

            // The environment is the hidden argument after the declared ones,
            // which is rune's convention.
            if let Some(environment) = environment {
                vm.stack_mut().push(Value::tuple(environment.clone()));
            }

            return Ok(None);
        }

        // One execution runs one unit. A value from another unit cannot be
        // spliced in, and building a machine for it would nest native frames
        // with no handle on the level below, so it is reported instead (see
        // `docs/hola/vm-architecture.md` §6 #30).
        Err(VmError::new(VmErrorKind::ForeignFunction {
            hash: self.hash(),
        }))
    }
}

impl Dismantle for Function {
    fn dismantle(&mut self, out: &mut Handover<'_>) {
        if let Inner::Closure { environment, .. } = &mut self.inner {
            out.extend(std::mem::take(environment));
        }
    }
}

impl fmt::Debug for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Function")
            .field("hash", &self.hash)
            .field("call", &self.call_convention())
            .finish()
    }
}

impl PartialEq for Function {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop(
        _: &mut hola_bytecode::stack::Stack,
        _: Address,
        _: usize,
        _: Output,
        _: &dyn hola_bytecode::host::HostCtx,
    ) -> Result<(), VmError> {
        Ok(())
    }

    #[test]
    fn handler_functions_report_their_shape() {
        let hash = Hash::type_hash(["Noop"]);
        let function = Function::from_handler(FunctionHandler::new("Noop", 0, noop), hash);

        assert_eq!(function.hash(), hash);
        assert_eq!(function.call_convention(), Call::Immediate);
        assert_eq!(function.arity(), Some(0));
        assert_eq!(function, function.clone());
    }
}
