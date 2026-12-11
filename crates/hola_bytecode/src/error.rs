//! VM errors.
//!
//! Mirrors rune's `VmError`/`VmErrorKind` split: a structured kind which says
//! *what* went wrong and carries the types involved, wrapped in an error which
//! says *where* — instruction pointer and source span. Hosts produce these too,
//! so the type lives in the contract crate rather than in the VM.

use std::fmt;

use hola_core::{Hash, Span};

use crate::any_obj::TypeInfo;
use crate::inst::InstOp;
use crate::panic::Panic;
use crate::shared::AccessError;
use crate::stack::{SliceError, StackError};
use crate::unit::{BadInstruction, BadJump};
use crate::value::{Object, Value};

/// One frame of the trace an error collected while unwinding.
///
/// Mirrors rune's backtrace, but records what HOLA has: the source span and the
/// object-tree location the instruction was compiled from
/// (`Program.home.ConsoleOut.text`). The resolved `file:line:column` lives on
/// the error itself, where the unit's source table is still available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceFrame {
    /// The instruction pointer the frame was executing.
    pub ip: usize,
    /// The source span of that instruction, if debug info has one.
    pub span: Option<Span>,
    /// The object-tree location of that instruction, if it has one.
    pub location: Option<String>,
}

impl fmt::Display for TraceFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.location, self.span) {
            (Some(location), Some(span)) => write!(f, "{location} (ip {}, span {span})", self.ip),
            (Some(location), None) => write!(f, "{location} (ip {})", self.ip),
            (None, Some(span)) => write!(f, "ip {} (span {span})", self.ip),
            (None, None) => write!(f, "ip {}", self.ip),
        }
    }
}

/// A resolved source position: the file name and `line:column` a failure
/// report prints.
///
/// The VM resolves a byte span through the unit's source table when the error
/// is raised, because only the unit knows which file the span came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLocation {
    /// The source id in the unit which raised the error.
    pub file: u32,
    /// The file name, as the compiler was told it.
    pub name: String,
    /// 1-based line.
    pub line: usize,
    /// 1-based column.
    pub column: usize,
    /// The byte range the position came from.
    pub span: Span,
}

/// A VM error.
#[derive(Debug, Clone)]
pub struct VmError {
    kind: Box<VmErrorKind>,
    code: Option<String>,
    details: Option<Value>,
    ip: Option<usize>,
    span: Option<Span>,
    source: Option<SourceLocation>,
    location: Option<String>,
    trace: Vec<TraceFrame>,
}

impl VmError {
    /// Construct a new error.
    pub fn new(kind: VmErrorKind) -> Self {
        Self {
            kind: Box::new(kind),
            code: None,
            details: None,
            ip: None,
            span: None,
            source: None,
            location: None,
            trace: Vec::new(),
        }
    }

    /// Construct an error for something which is not implemented yet.
    pub fn unimplemented(feature: &'static str) -> Self {
        Self::new(VmErrorKind::Unimplemented { feature })
    }

    /// Construct an error raised by a host.
    pub fn host(message: impl Into<String>) -> Self {
        Self::new(VmErrorKind::Host {
            message: message.into(),
        })
    }

    /// Construct a host error with a stable error code
    /// (`docs/hola/failure.md` §9).
    pub fn host_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::host(message).with_code(code)
    }

    /// Construct an `Assert` failure. It is deliberately not catchable.
    pub fn assertion(
        code: impl Into<String>,
        message: impl Into<String>,
        details: Option<Value>,
    ) -> Self {
        Self::new(VmErrorKind::Assert {
            code: code.into(),
            message: message.into(),
            details,
        })
    }

    /// Construct a re-raised error from an `error` object.
    pub fn raised(value: Value) -> Self {
        let code = value
            .as_object()
            .and_then(|object| object.get("code").cloned())
            .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
            .unwrap_or_else(|| "host".to_owned());

        Self::new(VmErrorKind::Raised { value }).with_code(code)
    }

    /// Attach a stable error code.
    #[must_use]
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// Attach structured details (`failure.md` §6).
    #[must_use]
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    /// The stable error code (`failure.md` §9).
    pub fn code(&self) -> &str {
        self.code.as_deref().unwrap_or(match self.kind.as_ref() {
            VmErrorKind::Assert { code, .. } => code.as_str(),
            VmErrorKind::Host { .. } | VmErrorKind::Raised { .. } => "host",
            VmErrorKind::DivideByZero => "divide_by_zero",
            VmErrorKind::Overflow => "overflow",
            VmErrorKind::Underflow => "underflow",
            _ => "host",
        })
    }

    /// Whether an `on_error` region may catch this failure.
    ///
    /// Only user-data / host failures are catchable. Type errors, arithmetic
    /// errors, `Assert`, panics and execution limits are not
    /// (`docs/hola/failure.md` §2).
    pub fn is_catchable(&self) -> bool {
        matches!(
            self.kind.as_ref(),
            VmErrorKind::Host { .. } | VmErrorKind::Raised { .. }
        )
    }

    /// Turn this failure into the `error` object a handler reads.
    pub fn as_value(&self) -> Value {
        let mut object = Object::new();

        object.insert("code", Value::string(self.code()));
        object.insert("message", Value::string(self.kind.to_string()));

        let command = self
            .location
            .as_deref()
            .and_then(|location| location.rsplit('.').next())
            .unwrap_or("");

        object.insert("command", Value::string(command));

        if let Some(details) = &self.details {
            object.insert("details", details.clone());
        } else if let VmErrorKind::Assert {
            details: Some(details),
            ..
        } = self.kind.as_ref()
        {
            object.insert("details", details.clone());
        }

        if let VmErrorKind::Raised { value } = self.kind.as_ref() {
            if let Some(details) = value
                .as_object()
                .and_then(|object| object.get("details").cloned())
            {
                object.insert("details", details);
            }
        }

        Value::object(object)
    }

    /// Construct an error for a panic value.
    pub fn panic(panic: Panic) -> Self {
        Self::new(VmErrorKind::Panic { panic })
    }

    /// Attach the instruction pointer the error happened at.
    #[must_use]
    pub fn with_ip(mut self, ip: usize) -> Self {
        if self.ip.is_none() {
            self.ip = Some(ip);
        }

        self
    }

    /// Attach the source span the error happened at.
    #[must_use]
    pub fn with_span(mut self, span: Span) -> Self {
        if self.span.is_none() {
            self.span = Some(span);
        }

        self
    }

    /// The kind of the error.
    #[inline]
    pub fn kind(&self) -> &VmErrorKind {
        &self.kind
    }

    /// Consume the error, yielding its kind.
    #[inline]
    pub fn into_kind(self) -> VmErrorKind {
        *self.kind
    }

    /// The instruction pointer the error happened at, if known.
    #[inline]
    pub fn ip(&self) -> Option<usize> {
        self.ip
    }

    /// Structured details attached with [`VmError::with_details`].
    #[inline]
    pub fn details(&self) -> Option<&Value> {
        self.details.as_ref()
    }

    /// The source span the error happened at, if known.
    #[inline]
    pub fn span(&self) -> Option<Span> {
        self.span
    }

    /// Attach a resolved source position.
    #[must_use]
    pub fn with_source(mut self, source: SourceLocation) -> Self {
        if self.source.is_none() {
            self.span = Some(source.span);
            self.source = Some(source);
        }

        self
    }

    /// The resolved source position, if the unit had a source table.
    #[inline]
    pub fn source(&self) -> Option<&SourceLocation> {
        self.source.as_ref()
    }

    /// Attach the object-tree location the error happened at.
    #[must_use]
    pub fn with_location(mut self, location: impl Into<String>) -> Self {
        if self.location.is_none() {
            self.location = Some(location.into());
        }

        self
    }

    /// The object-tree location the error happened at, if known.
    #[inline]
    pub fn location(&self) -> Option<&str> {
        self.location.as_deref()
    }

    /// Record a frame while unwinding.
    ///
    /// Frames are recorded innermost first, which is the order they are popped.
    pub fn push_frame(&mut self, frame: TraceFrame) {
        self.trace.push(frame);
    }

    /// The call trace collected while unwinding.
    #[inline]
    pub fn trace(&self) -> &[TraceFrame] {
        &self.trace
    }
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(source) = &self.source {
            match &self.location {
                Some(location) => write!(
                    f,
                    "at {}:{}:{} ({location}): {}",
                    source.name, source.line, source.column, self.kind
                )?,
                None => write!(
                    f,
                    "at {}:{}:{}: {}",
                    source.name, source.line, source.column, self.kind
                )?,
            }

            for frame in &self.trace {
                write!(f, "\n  in {frame}")?;
            }

            return Ok(());
        }

        match (&self.location, self.ip, self.span) {
            (Some(location), Some(ip), Some(span)) => write!(
                f,
                "at {location} (instruction {ip}, span {span}): {}",
                self.kind
            )?,
            (Some(location), Some(ip), None) => {
                write!(f, "at {location} (instruction {ip}): {}", self.kind)?
            }
            (Some(location), None, _) => write!(f, "at {location}: {}", self.kind)?,
            (None, Some(ip), Some(span)) => {
                write!(f, "at instruction {ip} (span {span}): {}", self.kind)?
            }
            (None, Some(ip), None) => write!(f, "at instruction {ip}: {}", self.kind)?,
            (None, None, Some(span)) => write!(f, "at span {span}: {}", self.kind)?,
            (None, None, None) => self.kind.fmt(f)?,
        }

        for frame in &self.trace {
            write!(f, "\n  in {frame}")?;
        }

        Ok(())
    }
}

impl std::error::Error for VmError {}

impl From<VmErrorKind> for VmError {
    #[inline]
    fn from(kind: VmErrorKind) -> Self {
        Self::new(kind)
    }
}

impl From<StackError> for VmError {
    #[inline]
    fn from(error: StackError) -> Self {
        Self::new(VmErrorKind::StackError { error })
    }
}

impl From<SliceError> for VmError {
    #[inline]
    fn from(error: SliceError) -> Self {
        Self::new(VmErrorKind::SliceError { error })
    }
}

impl From<AccessError> for VmError {
    #[inline]
    fn from(error: AccessError) -> Self {
        Self::new(VmErrorKind::AccessError { error })
    }
}

impl From<BadInstruction> for VmError {
    #[inline]
    fn from(error: BadInstruction) -> Self {
        Self::new(VmErrorKind::BadInstruction { error })
    }
}

impl From<BadJump> for VmError {
    #[inline]
    fn from(error: BadJump) -> Self {
        Self::new(VmErrorKind::BadJump { error })
    }
}

/// Why an execution stopped short of returning.
///
/// Mirrors rune's `VmHaltInfo`: the reason a machine halted which is *not* an
/// error, surfaced as one when a synchronous driver meets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HaltedInfo {
    /// Execution ran out of budget.
    Limited,
    /// Execution was asked to stop by its host.
    Cancelled,
    /// Execution yielded a value.
    Yielded,
    /// Execution is waiting on a future.
    Awaited,
}

impl fmt::Display for HaltedInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HaltedInfo::Limited => "limited",
            HaltedInfo::Cancelled => "cancelled",
            HaltedInfo::Yielded => "yielded",
            HaltedInfo::Awaited => "awaited",
        })
    }
}

/// What went wrong.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum VmErrorKind {
    // -- stack and unit addressing --------------------------------------
    /// A stack address did not point at a live slot.
    StackError { error: StackError },
    /// A stack slice did not fit.
    SliceError { error: SliceError },
    /// A value could not be borrowed.
    AccessError { error: AccessError },
    /// The instruction pointer did not point at an instruction.
    BadInstruction { error: BadInstruction },
    /// A jump offset could not be translated.
    BadJump { error: BadJump },
    /// The instruction pointer ran past the end of the unit.
    IpOutOfBounds { ip: usize },
    /// A function was not in the unit or the context.
    ///
    /// `name` is the dotted name the compiler recorded for the hash, when it
    /// recorded one — a message about `fn.now` is worth more to a program's
    /// author than a message about `3f9a…`.
    MissingFunction { hash: Hash, name: Option<String> },
    /// A function value belongs to a unit other than the one the machine runs.
    ///
    /// One execution runs one unit: a value from another unit cannot be spliced
    /// in, and building a machine for it would nest native frames without a
    /// handle on the level below (`docs/hola/vm-architecture.md` §6 #30).
    ForeignFunction { hash: Hash },
    /// A constant was not in the unit's constant pool.
    MissingConstant { hash: Hash },
    /// A static string slot was not in the unit.
    MissingStaticString { slot: usize },
    /// An object key set slot was not in the unit.
    MissingObjectKeys { slot: usize },
    /// A drop set slot was not in the unit.
    MissingDropSet { slot: usize },
    /// A global slot was not declared by the unit.
    MissingGlobal { slot: usize },
    /// A function was called with the wrong number of arguments.
    BadArgumentCount {
        expected: crate::handler::Arity,
        actual: usize,
    },
    /// A closure was called without its captured environment.
    MissingEnvironment { hash: Hash },

    // -- type errors ----------------------------------------------------
    /// A value was not of the expected type.
    ExpectedType {
        expected: &'static str,
        actual: TypeInfo,
    },
    /// A binary operation is not supported for the operands.
    UnsupportedBinaryOperation {
        op: InstOp,
        lhs: TypeInfo,
        rhs: TypeInfo,
    },
    /// An arithmetic, bitwise or shift operation is not supported.
    UnsupportedOperation {
        op: &'static str,
        lhs: TypeInfo,
        rhs: TypeInfo,
    },
    /// A unary operation is not supported for the operand.
    UnsupportedUnaryOperation { op: &'static str, value: TypeInfo },
    /// Indexing is not supported for the target and index.
    UnsupportedIndexGet { target: TypeInfo, index: TypeInfo },
    /// Index assignment is not supported for the target and index.
    UnsupportedIndexSet { target: TypeInfo, index: TypeInfo },
    /// A field was not present on an object.
    MissingField { target: TypeInfo, field: String },

    // -- resource limits ------------------------------------------------
    /// A value graph nested deeper than the bound allows.
    MaxValueDepth { max: usize },
    /// Executions nested deeper than the bound allows.
    // -- numeric --------------------------------------------------------
    /// Division or remainder by zero.
    DivideByZero,
    /// Arithmetic overflow.
    Overflow,
    /// Arithmetic underflow.
    Underflow,
    /// An index was out of bounds.
    IndexOutOfBounds { index: i64, len: usize },
    /// An index was out of range.
    OutOfRange { value: i64, min: i64, max: i64 },

    // -- control --------------------------------------------------------
    /// A panic was raised.
    Panic { panic: Panic },
    /// Execution ran out of budget.
    BudgetExhausted,
    /// The machine stopped for a reason a synchronous driver cannot continue.
    Halted { halt: HaltedInfo },
    /// A feature which is part of the design but not implemented yet.
    Unimplemented { feature: &'static str },
    /// A format template was invalid or ran out of arguments.
    FormatError { message: String },
    /// A host raised an error.
    Host { message: String },
    /// A deliberate invariant check failed (`failure.md` §5). Never catchable.
    Assert {
        code: String,
        message: String,
        details: Option<Value>,
    },
    /// An error object raised by `Raise` (`failure.md` §13).
    Raised { value: Value },
}

impl fmt::Display for VmErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmErrorKind::StackError { error } => error.fmt(f),
            VmErrorKind::SliceError { error } => error.fmt(f),
            VmErrorKind::AccessError { error } => error.fmt(f),
            VmErrorKind::BadInstruction { error } => error.fmt(f),
            VmErrorKind::BadJump { error } => error.fmt(f),
            VmErrorKind::IpOutOfBounds { ip } => {
                write!(f, "instruction pointer {ip} is out of bounds")
            }
            VmErrorKind::MissingFunction { hash, name } => match name {
                Some(name) => write!(f, "no function named `{name}`"),
                None => write!(f, "no function with hash {hash}"),
            },
            VmErrorKind::ForeignFunction { hash } => {
                write!(f, "function {hash:?} belongs to another unit")
            }
            VmErrorKind::MissingConstant { hash } => write!(f, "missing constant {hash:?}"),
            VmErrorKind::MissingStaticString { slot } => {
                write!(f, "missing static string in slot {slot}")
            }
            VmErrorKind::MissingObjectKeys { slot } => {
                write!(f, "missing object keys in slot {slot}")
            }
            VmErrorKind::MissingDropSet { slot } => write!(f, "missing drop set in slot {slot}"),
            VmErrorKind::MissingGlobal { slot } => write!(f, "missing global slot {slot}"),
            VmErrorKind::BadArgumentCount { expected, actual } => {
                write!(f, "expected {expected}, got {actual}")
            }
            VmErrorKind::MissingEnvironment { hash } => {
                write!(
                    f,
                    "function {hash:?} captures values and needs its environment"
                )
            }
            VmErrorKind::ExpectedType { expected, actual } => {
                write!(f, "expected `{expected}`, found `{actual}`")
            }
            VmErrorKind::UnsupportedBinaryOperation { op, lhs, rhs } => {
                write!(f, "cannot apply `{op}` to `{lhs}` and `{rhs}`")
            }
            VmErrorKind::UnsupportedOperation { op, lhs, rhs } => {
                write!(f, "cannot apply `{op}` to `{lhs}` and `{rhs}`")
            }
            VmErrorKind::UnsupportedUnaryOperation { op, value } => {
                write!(f, "cannot apply `{op}` to `{value}`")
            }
            VmErrorKind::UnsupportedIndexGet { target, index } => {
                write!(f, "cannot index `{target}` with `{index}`")
            }
            VmErrorKind::UnsupportedIndexSet { target, index } => {
                write!(f, "cannot assign to `{target}` indexed by `{index}`")
            }
            VmErrorKind::MissingField { target, field } => {
                write!(f, "`{target}` has no field `{field}`")
            }
            VmErrorKind::MaxValueDepth { max } => {
                write!(f, "value is nested deeper than the maximum of {max}")
            }

            VmErrorKind::DivideByZero => write!(f, "divide by zero"),
            VmErrorKind::Overflow => write!(f, "arithmetic overflow"),
            VmErrorKind::Underflow => write!(f, "arithmetic underflow"),
            VmErrorKind::IndexOutOfBounds { index, len } => {
                write!(f, "index {index} is out of bounds for length {len}")
            }
            VmErrorKind::OutOfRange { value, min, max } => {
                write!(f, "{value} is out of range {min}..={max}")
            }
            VmErrorKind::Panic { panic } => write!(f, "panic: {panic}"),
            VmErrorKind::BudgetExhausted => write!(f, "execution budget exhausted"),
            VmErrorKind::Halted { halt } => write!(f, "execution halted: {halt}"),
            VmErrorKind::Unimplemented { feature } => write!(f, "`{feature}` is not implemented"),
            VmErrorKind::FormatError { message } => write!(f, "format error: {message}"),
            VmErrorKind::Host { message } => write!(f, "{message}"),
            VmErrorKind::Assert { message, .. } => write!(f, "{message}"),
            VmErrorKind::Raised { value } => {
                let message = value
                    .as_object()
                    .and_then(|object| object.get("message").cloned())
                    .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()));

                match message {
                    Some(message) => write!(f, "{message}"),
                    None => value.fmt(f),
                }
            }
        }
    }
}

impl std::error::Error for VmErrorKind {}

impl VmErrorKind {
    /// Construct an error for a value of an unexpected type.
    pub fn expected(expected: &'static str, value: &Value) -> Self {
        Self::ExpectedType {
            expected,
            actual: value.type_info(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inst::Address;

    #[test]
    fn carries_location() {
        let error = VmError::new(VmErrorKind::DivideByZero)
            .with_ip(7)
            .with_span(Span::new(10, 20));

        assert_eq!(error.ip(), Some(7));
        assert_eq!(error.span(), Some(Span::new(10, 20)));
        assert_eq!(
            error.to_string(),
            "at instruction 7 (span 10..20): divide by zero"
        );
    }

    #[test]
    fn carries_the_unwind_trace() {
        let mut error = VmError::new(VmErrorKind::DivideByZero).with_ip(9);

        error.push_frame(TraceFrame {
            ip: 3,
            span: None,
            location: Some("Program.home.ConsoleOut.text".to_owned()),
        });

        assert_eq!(error.trace().len(), 1);
        assert!(error
            .to_string()
            .contains("in Program.home.ConsoleOut.text (ip 3)"));
    }

    #[test]
    fn location_is_set_once() {
        let error = VmError::new(VmErrorKind::DivideByZero)
            .with_ip(7)
            .with_ip(9);
        assert_eq!(error.ip(), Some(7));
    }

    #[test]
    fn converts_from_underlying_errors() {
        let error = VmError::from(StackError {
            addr: Address::new(3),
        });
        assert!(matches!(error.kind(), VmErrorKind::StackError { .. }));
        assert!(error.to_string().contains("out-of-bounds stack entry 3"));
    }

    #[test]
    fn expected_type_names_the_actual_type() {
        let kind = VmErrorKind::expected("int", &Value::string("x"));
        assert!(kind.to_string().contains("expected `int`"));
        assert!(kind.to_string().contains("string"));
    }
}
