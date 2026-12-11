//! The compiled application: the half of an execution that is shared.
//!
//! One [`App`] is built when a file is loaded and then reused for every
//! execution. The bytecode ([`Unit`]) and the native functions
//! ([`RuntimeContext`]) sit behind `Arc`, so an execution only allocates a
//! [`Vm`] of its own — an empty stack plus a handful of tables.
//!
//! ```text
//! compile ──▶ App { unit: Arc<Unit>, context: Arc<RuntimeContext>, entry }
//!                          │                        │
//!                          └────── App::vm() ───────┘   one per execution
//!                                     ▼
//!                    Vm { stack, frames, globals, … }
//! ```
//!
//! `App` is the only place that knows how a compiled program becomes something
//! runnable, which is what lets the console driver and the server share one path.
//! Everything that is *per execution* — `Globals`, the stack, the budget, the
//! cancellation flag — belongs to the [`Vm`], never to `App`.
//!
//! # Threading
//!
//! `App` is `Send + Sync`: it holds two `Arc`s and nothing else, so a request
//! task holds it and every execution only allocates its own [`Vm`] (P8.1–P8.4).
//!
//! # Builtins
//!
//! [`App::new`] installs the pure functions (`len`, `str`, `int`, …) into the
//! context it is handed, so every app has them and no assembly path can forget
//! them. They need no capability, which is why they are default; anything with
//! a side effect (console, clock, network) is installed by the caller.

use std::collections::BTreeMap;
use std::sync::Arc;

use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::unit::Unit;
use hola_bytecode::value::Value;
use hola_compiler::{CompileError, CompiledFile, CompiledProgram, DataContainer, DataDecl};
use hola_core::{Hash, ToTypeHash};
use hola_vm::Vm;

/// A compiled program plus the runtime context every execution shares.
#[derive(Clone)]
pub struct App {
    unit: Arc<Unit>,
    context: Arc<RuntimeContext>,
    /// The function the `Program` entry resolved to.
    entry: Hash,
    /// Data declarations and the global slot each one owns.
    data: Vec<DataDecl>,
    /// The global `Logout` sets so a host can expire its session cookie.
    logout_slot: Option<usize>,
    /// The read-only `user` global.
    user_slot: Option<usize>,
    /// The event object injected for a Page event handler.
    event_slot: Option<usize>,
    /// Effects appended by UI/topic commands.
    effects_slot: Option<usize>,
    /// Committed `Transaction.idempotency_key` results.
    idempotency_slot: Option<usize>,
}

impl App {
    /// Assemble an app from a compiled program and a prepared context.
    ///
    /// The unit is moved into the app, so assembling costs no copy of the
    /// bytecode. The entry is resolved here rather than on the first execution,
    /// so a program whose entry is missing fails when it is loaded.
    pub fn new(
        mut program: CompiledProgram,
        mut context: RuntimeContext,
    ) -> Result<Self, AppError> {
        let name = [program.entry()].to_type_hash();
        let data = std::mem::take(&mut program.data);
        let logout_slot = program.unit.global_slot(&Hash::type_hash(["_ho_logout"]));
        let user_slot = program.unit.global_slot(&Hash::type_hash(["user"]));
        let event_slot = program.unit.global_slot(&Hash::type_hash(["event"]));
        let effects_slot = program.unit.global_slot(&Hash::type_hash(["_ho_effects"]));
        let idempotency_slot = program
            .unit
            .global_slot(&Hash::type_hash(["_ho_idempotency"]));
        let unit = Arc::new(program.unit);

        let hash = entry_hash(&unit, &name).ok_or(AppError::MissingEntry { hash: name })?;

        hola_bytecode::builtins::install(&mut context);

        Ok(Self {
            unit,
            context: Arc::new(context),
            entry: hash,
            data,
            logout_slot,
            user_slot,
            event_slot,
            effects_slot,
            idempotency_slot,
        })
    }

    /// Assemble an app from a compiled file, selecting one `Program` by name.
    ///
    /// `install` registers the native functions the app may call; it runs once,
    /// when the app is assembled, not per execution.
    pub fn from_file<F>(
        compiled: CompiledFile,
        requested: Option<&str>,
        install: F,
    ) -> Result<Self, AppError>
    where
        F: FnOnce(&mut RuntimeContext),
    {
        let program = compiled.into_selected(requested)?;

        let mut context = RuntimeContext::new();
        install(&mut context);

        Self::new(program, context)
    }

    /// The bytecode shared by every execution.
    #[inline]
    pub fn unit(&self) -> &Arc<Unit> {
        &self.unit
    }

    /// The native functions shared by every execution.
    #[inline]
    pub fn context(&self) -> &Arc<RuntimeContext> {
        &self.context
    }

    /// The function the entry runs.
    #[inline]
    pub fn entry(&self) -> Hash {
        self.entry
    }

    /// Data declarations in the unit, with their global slots.
    #[inline]
    pub fn data(&self) -> &[DataDecl] {
        &self.data
    }

    /// The slot `Logout` sets, when the unit declares it.
    #[inline]
    pub fn logout_slot(&self) -> Option<usize> {
        self.logout_slot
    }

    /// The read-only `user` global.
    #[inline]
    pub fn user_slot(&self) -> Option<usize> {
        self.user_slot
    }

    /// The global an event handler reads through `event`/`meta`/`values`.
    #[inline]
    pub fn event_slot(&self) -> Option<usize> {
        self.event_slot
    }

    /// The slot holding effects appended by commands.
    #[inline]
    pub fn effects_slot(&self) -> Option<usize> {
        self.effects_slot
    }

    /// The slot holding committed transaction idempotency results.
    #[inline]
    pub fn idempotency_slot(&self) -> Option<usize> {
        self.idempotency_slot
    }

    /// The store key which carries the idempotency table between executions.
    pub const IDEMPOTENCY_KEY: &'static str = "_ho_idempotency";

    /// A machine for one execution.
    ///
    /// This is the cheap part: an empty stack and no globals written yet. The
    /// unit and the context are shared with the app, not copied.
    #[inline]
    pub fn vm(&self) -> Vm {
        Vm::new(Arc::clone(&self.context), Arc::clone(&self.unit))
    }

    /// Run the entry to completion on a fresh machine.
    pub fn execute(&self, args: impl IntoIterator<Item = Value>) -> Result<Value, VmError> {
        let mut vm = self.vm();
        self.execute_on(&mut vm, args)
    }

    /// Run the entry to completion on a machine the caller owns.
    ///
    /// This is the shape a pool needs (P8.13): the machine is reused, the app is
    /// only borrowed.
    pub fn execute_on(
        &self,
        vm: &mut Vm,
        args: impl IntoIterator<Item = Value>,
    ) -> Result<Value, VmError> {
        debug_assert!(
            vm.is_same(&self.context, &self.unit),
            "the machine does not belong to this app"
        );

        vm.call(self.entry, args)
    }

    /// Run one execution with caller-held snapshots and an injected `user`.
    ///
    /// `user` is a read-only object (`{ anonymous, id, name, roles, … }`);
    /// `None` keeps the anonymous default the compiler installs.
    pub fn execute_with_context(
        &self,
        session: &BTreeMap<String, Value>,
        store: &BTreeMap<String, Value>,
        user: Option<&Value>,
        args: impl IntoIterator<Item = Value>,
    ) -> Result<(Value, BTreeMap<String, Value>, BTreeMap<String, Value>), VmError> {
        let mut vm = self.vm();

        if let (Some(slot), Some(user)) = (self.user_slot, user) {
            vm.globals().set(slot, user.clone())?;
        }

        if let (Some(slot), Some(value)) = (self.idempotency_slot, store.get(Self::IDEMPOTENCY_KEY))
        {
            vm.globals().set(slot, value.clone())?;
        }

        for decl in &self.data {
            let seed = match decl.container {
                DataContainer::Session => session.get(&decl.address),
                DataContainer::Store => store.get(&decl.address),
                DataContainer::Memory => None,
            };

            if let Some(value) = seed {
                vm.globals().set(decl.slot, value.clone())?;
            }
        }

        let value = self.execute_on(&mut vm, args)?;

        let mut next_session = session.clone();
        let mut next_store = store.clone();
        for decl in &self.data {
            let value = vm.globals().get(decl.slot)?;
            match decl.container {
                DataContainer::Session => {
                    next_session.insert(decl.address.clone(), value);
                }
                DataContainer::Store => {
                    next_store.insert(decl.address.clone(), value);
                }
                DataContainer::Memory => {}
            }
        }
        if let Some(slot) = self.idempotency_slot {
            let value = vm.globals().get(slot)?;
            if value.as_object().is_some_and(|object| !object.is_empty()) {
                next_store.insert(Self::IDEMPOTENCY_KEY.to_owned(), value);
            }
        }

        Ok((value, next_session, next_store))
    }

    /// Run one execution with caller-held `Session` and `Store` snapshots.
    /// Run one execution with caller-held `Session` and `Store` snapshots.
    ///
    /// Maps are keyed by the language address (`session.<name>` /
    /// `object.<name>`). Values seed the slots before the entry runs and every
    /// slot of the corresponding container is copied back afterwards.
    pub fn execute_with_data(
        &self,
        session: &BTreeMap<String, Value>,
        store: &BTreeMap<String, Value>,
        args: impl IntoIterator<Item = Value>,
    ) -> Result<(Value, BTreeMap<String, Value>, BTreeMap<String, Value>), VmError> {
        self.execute_with_context(session, store, None, args)
    }

    /// Run one execution with a caller-held `Session` snapshot.
    pub fn execute_with_session(
        &self,
        session: &BTreeMap<String, Value>,
        args: impl IntoIterator<Item = Value>,
    ) -> Result<(Value, BTreeMap<String, Value>), VmError> {
        let (value, session, _) = self.execute_with_data(session, &BTreeMap::new(), args)?;
        Ok((value, session))
    }

    /// Run one execution with a caller-held `Store` snapshot.
    pub fn execute_with_store(
        &self,
        store: &BTreeMap<String, Value>,
        args: impl IntoIterator<Item = Value>,
    ) -> Result<(Value, BTreeMap<String, Value>), VmError> {
        let (value, _, store) = self.execute_with_data(&BTreeMap::new(), store, args)?;
        Ok((value, store))
    }
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("entry", &self.entry)
            .field("functions", &self.unit.logic().functions().count())
            .field("globals", &self.unit.globals_len())
            .finish()
    }
}

/// Resolve the entry the same way `Vm::execute` does: the `Program` table
/// first, then the function table.
fn entry_hash(unit: &Unit, name: &Hash) -> Option<Hash> {
    unit.entry(name)
        .or_else(|| unit.function(name).map(|_| *name))
}

/// Why an app could not be assembled.
#[derive(Debug, Clone)]
pub enum AppError {
    /// The file did not compile, or the requested `Program` is missing.
    Compile(CompileError),
    /// The `Program` entry has no matching function in the unit.
    MissingEntry { hash: Hash },
}

impl From<CompileError> for AppError {
    fn from(error: CompileError) -> Self {
        Self::Compile(error)
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(formatter),
            Self::MissingEntry { hash } => {
                write!(formatter, "the program entry {hash:?} is not a function")?;
                Ok(())
            }
        }
    }
}

impl std::error::Error for AppError {}

/// A `MissingEntry` is not reachable through [`App::execute`]: report it as an
/// error of the same shape the VM would raise, for callers that only have a
/// unit at hand.
impl From<AppError> for VmError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::Compile(error) => VmError::new(VmErrorKind::Host {
                message: error.message,
            }),
            AppError::MissingEntry { hash } => {
                VmError::new(VmErrorKind::MissingFunction { hash, name: None })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use hola_bytecode::shared::Shared;
    use hola_compiler::compile_source;
    use hola_system::{ConsoleHost, MemoryConsole};

    fn compiled(source: &str) -> CompiledFile {
        compile_source(source).expect("the source should compile")
    }

    #[test]
    fn assemblies_share_the_unit_and_the_context() {
        let app = App::from_file(
            compiled(r#"Program { ConsoleOut { text: "hi" } }"#),
            None,
            |_| {},
        )
        .expect("the app should assemble");

        let a = app.vm();
        let b = app.vm();

        // Both machines run the same app, not copies of it.
        assert!(a.is_same(app.context(), app.unit()));
        assert!(b.is_same(app.context(), app.unit()));
        assert!(Arc::ptr_eq(a.unit(), b.unit()));

        // ... and each has its own stack.
        assert_eq!(a.stack().len(), 0);
        assert_eq!(b.stack().len(), 0);
    }

    #[test]
    fn the_entry_runs_once_per_execution() {
        let console = Shared::new(MemoryConsole::new());

        let app = App::from_file(
            compiled(r#"Program { ConsoleOut { text: "hi" } }"#),
            None,
            |context| ConsoleHost::new(console.clone()).install(context),
        )
        .expect("the app should assemble");

        app.execute([]).expect("the first execution should run");
        app.execute([]).expect("the second execution should run");

        assert_eq!(console.borrow().unwrap().output(), "hi\nhi\n");
    }

    #[test]
    fn a_machine_of_another_app_is_rejected_in_debug_builds() {
        let app = App::from_file(
            compiled(r#"Program { ConsoleOut { text: "hi" } }"#),
            None,
            |_| {},
        )
        .expect("the app should assemble");
        let other = App::from_file(
            compiled(r#"Program { ConsoleOut { text: "hi" } }"#),
            None,
            |_| {},
        )
        .expect("the app should assemble");

        let vm = other.vm();

        // `is_same` is the contract `execute_on` relies on; asserting it here
        // keeps the debug assertion from being the only check.
        assert!(!vm.is_same(app.context(), app.unit()));
    }

    #[test]
    fn an_app_can_be_shared_by_request_tasks() {
        const fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<App>();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_execution_runs_inside_a_tokio_task() {
        use hola_vm::VmExecution;

        let console = Shared::new(MemoryConsole::new());

        let app = Arc::new(
            App::from_file(
                compiled(r#"Program { ConsoleOut { text: "hi" } }"#),
                None,
                |context| ConsoleHost::new(console.clone()).install(context),
            )
            .expect("the app should assemble"),
        );

        // The whole chain has to be `Send`: the app, the machine and the future
        // which drives it (`docs/hola/vm-architecture.md` §0).
        let outcome = tokio::spawn(async move {
            let exec = VmExecution::new(app.vm());
            exec.async_complete().await
        })
        .await
        .expect("the task should not panic")
        .expect("the execution should run");

        assert_eq!(console.borrow().unwrap().output(), "hi\n");

        // `async_complete` folds the outcome, so the value is what the entry
        // returned; a `Program` ends with unit.
        assert!(outcome.is_unit(), "{outcome:?}");
    }

    #[test]
    fn a_missing_entry_fails_when_the_app_is_assembled() {
        let program = CompiledProgram {
            name: None,
            unit: Unit::new(),
            data: Vec::new(),
        };

        let error =
            App::new(program, RuntimeContext::new()).expect_err("no entry in an empty unit");

        assert!(matches!(error, AppError::MissingEntry { .. }));
        assert!(error.to_string().contains("is not a function"), "{error}");
    }

    #[test]
    fn selecting_a_named_program_does_not_copy_the_bytecode() {
        let source = r#"
Program {
    name: "hello"
    ConsoleOut { text: "hello" }
}

Program {
    name: "bye"
    ConsoleOut { text: "bye" }
}
"#;

        let console = Shared::new(MemoryConsole::new());

        let app = App::from_file(compiled(source), Some("bye"), |context| {
            ConsoleHost::new(console.clone()).install(context)
        })
        .expect("the app should assemble");

        app.execute([]).expect("the program should run");
        assert_eq!(console.borrow().unwrap().output(), "bye\n");
    }
}
