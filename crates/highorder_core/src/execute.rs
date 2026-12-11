//! The async driver: how one HOLA execution runs inside a `tokio` task.
//!
//! A machine is a *synchronous* state machine (`docs/hola/vm-architecture.md`
//! §0): `run()` executes until it exits, runs out of budget, is cancelled, or
//! halts on a value which is not ready yet. This module is the loop which turns
//! that into a future — `Awaited` → `.await` → `run()` again — and it is the
//! only place in the workspace which knows both the VM and `tokio`.
//!
//! ```text
//! execute(app, cancel, limits).await
//!   loop: run() ─ Exited    → value
//!              ├ Limited    → ExecError::Budget
//!              ├ Cancelled  → ExecError::Cancelled
//!              └ Awaited    → poll the future, then run() again
//! ```
//!
//! # What a budget and a cancellation mean here
//!
//! A budget is the deterministic bound (`Budget`): the same program stops at the
//! same instruction. A cancellation is the non-deterministic one (`CancelFlag`):
//! a client went away, the process is shutting down. The driver reports them as
//! different errors on purpose.
//!
//! Cancelling a machine which is **suspended on a pending host future** works
//! differently: nothing is running, so the flag is not looked at. Use one of:
//!
//! - drop the future (which is what `tokio::time::timeout` and a task abort
//!   do), or
//! - build the command's future so that it watches the same `CancelFlag`.
//!
//! [`Budget`]: hola_vm::Budget
//! [`CancelFlag`]: hola_vm::CancelFlag

use std::collections::BTreeMap;
use std::sync::Arc;

use hola_bytecode::error::VmError;
use hola_bytecode::host::{BlockingExecutor, BlockingWork, HostFuture};
use hola_bytecode::value::Value;
use hola_vm::{CancelFlag, VmExecution, VmOutcome};

use crate::app::App;
use hola_compiler::DataContainer;

/// What one execution is allowed to spend.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Instructions the execution may run, or `None` for no limit.
    pub budget: Option<usize>,
}

impl Limits {
    /// No limit at all.
    #[inline]
    pub const fn unlimited() -> Self {
        Self { budget: None }
    }

    /// A limit of `instructions` instructions.
    #[inline]
    pub const fn budget(instructions: usize) -> Self {
        Self {
            budget: Some(instructions),
        }
    }
}

impl Default for Limits {
    #[inline]
    fn default() -> Self {
        Self::unlimited()
    }
}

/// Why an execution did not produce a value.
#[derive(Debug, Clone)]
pub enum ExecError {
    /// The program raised an error of its own.
    Vm(VmError),
    /// The execution ran out of budget ([`Limits::budget`]).
    Budget,
    /// The host asked the execution to stop ([`CancelFlag`]).
    Cancelled,
    /// The program produced a value which ends the execution without a result.
    Unsupported(&'static str),
}

impl From<VmError> for ExecError {
    #[inline]
    fn from(error: VmError) -> Self {
        Self::Vm(error)
    }
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Vm(error) => error.fmt(f),
            Self::Budget => f.write_str("the program ran out of its instruction budget"),
            Self::Cancelled => f.write_str("the program was cancelled"),
            Self::Unsupported(what) => write!(f, "{what} is not supported by this driver"),
        }
    }
}

impl std::error::Error for ExecError {}

/// Runs blocking host work on `tokio`'s blocking pool.
///
/// A machine has no thread pool of its own: a console read or a synchronous
/// database driver would otherwise hold a runtime worker for as long as it takes
/// (`docs/hola/vm-architecture.md` §0). This is the executor the driver installs
/// on every machine it creates.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioBlocking;

impl BlockingExecutor for TokioBlocking {
    fn spawn(&self, work: BlockingWork) -> HostFuture {
        HostFuture::new(async move {
            match tokio::task::spawn_blocking(work).await {
                Ok(result) => result,
                Err(error) => Err(VmError::host(format!(
                    "a blocking host call did not finish: {error}"
                ))),
            }
        })
    }
}

/// Run one execution of `app` to completion.
///
/// The returned future is `Send`, so it can be spawned on any `tokio` runtime;
/// the app is shared (`Arc`), and the machine, its stack and its globals belong
/// to this execution alone.
pub async fn execute(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
) -> Result<Value, ExecError> {
    let (value, _, _) =
        execute_with_data(app, cancel, limits, &BTreeMap::new(), &BTreeMap::new()).await?;
    Ok(value)
}

/// Run one execution with caller-held `Session` and `Store` snapshots.
///
/// The maps are keyed by the language address (`session.<name>` /
/// `object.<name>`), matching [`App::execute_with_data`]. The returned maps are
/// the snapshots after the execution; persisting them is the caller's job.
pub async fn execute_with_data(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
    session: &BTreeMap<String, Value>,
    store: &BTreeMap<String, Value>,
) -> Result<(Value, BTreeMap<String, Value>, BTreeMap<String, Value>), ExecError> {
    let (value, session, store, _) =
        execute_with_data_status(app, cancel, limits, session, store).await?;
    Ok((value, session, store))
}

/// Like [`execute_with_data`], also reporting whether the program logged out.
pub async fn execute_with_data_status(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
    session: &BTreeMap<String, Value>,
    store: &BTreeMap<String, Value>,
) -> Result<
    (
        Value,
        BTreeMap<String, Value>,
        BTreeMap<String, Value>,
        bool,
    ),
    ExecError,
> {
    execute_with_event_status(app, cancel, limits, session, store, None).await
}

/// Like [`execute_with_event_status`], with an injected read-only `user`.
pub async fn execute_with_event_status_user(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
    session: &BTreeMap<String, Value>,
    store: &BTreeMap<String, Value>,
    event: Option<&Value>,
    user: Option<&Value>,
) -> Result<
    (
        Value,
        BTreeMap<String, Value>,
        BTreeMap<String, Value>,
        bool,
    ),
    ExecError,
> {
    let (value, _, session, store, logged_out) =
        execute_with_effects_status_user(app, cancel, limits, session, store, event, user).await?;
    Ok((value, session, store, logged_out))
}

/// Like [`execute_with_data_status`], with an injected read-only `user`.
pub async fn execute_with_data_status_user(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
    session: &BTreeMap<String, Value>,
    store: &BTreeMap<String, Value>,
    user: Option<&Value>,
) -> Result<
    (
        Value,
        BTreeMap<String, Value>,
        BTreeMap<String, Value>,
        bool,
    ),
    ExecError,
> {
    execute_with_event_status_user(app, cancel, limits, session, store, None, user).await
}

/// Like [`execute_with_data_status`], with an optional Page event object.
pub async fn execute_with_event_status(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
    session: &BTreeMap<String, Value>,
    store: &BTreeMap<String, Value>,
    event: Option<&Value>,
) -> Result<
    (
        Value,
        BTreeMap<String, Value>,
        BTreeMap<String, Value>,
        bool,
    ),
    ExecError,
> {
    execute_with_event_status_user(app, cancel, limits, session, store, event, None).await
}

/// Like [`execute_with_event_status`], also returning the effects list.
pub async fn execute_with_effects_status(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
    session: &BTreeMap<String, Value>,
    store: &BTreeMap<String, Value>,
    event: Option<&Value>,
) -> Result<
    (
        Value,
        Value,
        BTreeMap<String, Value>,
        BTreeMap<String, Value>,
        bool,
    ),
    ExecError,
> {
    execute_with_effects_status_user(app, cancel, limits, session, store, event, None).await
}

/// Like [`execute_with_effects_status`], with an injected read-only `user`.
pub async fn execute_with_effects_status_user(
    app: Arc<App>,
    cancel: CancelFlag,
    limits: Limits,
    session: &BTreeMap<String, Value>,
    store: &BTreeMap<String, Value>,
    event: Option<&Value>,
    user: Option<&Value>,
) -> Result<
    (
        Value,
        Value,
        BTreeMap<String, Value>,
        BTreeMap<String, Value>,
        bool,
    ),
    ExecError,
> {
    let mut vm = app
        .vm()
        .with_cancel(cancel)
        .with_blocking(Arc::new(TokioBlocking));

    if let Some(budget) = limits.budget {
        vm.set_budget(budget);
    }

    if let (Some(slot), Some(user)) = (app.user_slot(), user) {
        vm.globals().set(slot, user.clone())?;
    }

    if let (Some(slot), Some(event)) = (app.event_slot(), event) {
        vm.globals().set(slot, event.clone())?;
    }

    if let (Some(slot), Some(value)) = (app.idempotency_slot(), store.get(App::IDEMPOTENCY_KEY)) {
        vm.globals().set(slot, value.clone())?;
    }

    for decl in app.data() {
        let seed = match decl.container {
            DataContainer::Session => session.get(&decl.address),
            DataContainer::Store => store.get(&decl.address),
            DataContainer::Memory => None,
        };
        if let Some(value) = seed {
            vm.globals().set(decl.slot, value.clone())?;
        }
    }

    vm.enter(app.entry(), [])?;

    let mut execution = VmExecution::new(vm);

    let value = match execution.resume().await? {
        VmOutcome::Complete(value) => value,
        VmOutcome::Limited => return Err(ExecError::Budget),
        VmOutcome::Cancelled => return Err(ExecError::Cancelled),
        _ => {
            return Err(ExecError::Unsupported(
                "a program which yields or awaits without completing",
            ))
        }
    };

    let mut next_session = session.clone();
    let mut next_store = store.clone();
    for decl in app.data() {
        let value = execution.vm().globals().get(decl.slot)?;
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

    let logged_out = app
        .logout_slot()
        .and_then(|slot| execution.vm().globals().get(slot).ok())
        .and_then(|value| value.as_bool())
        .unwrap_or(false);

    let effects = app
        .effects_slot()
        .and_then(|slot| execution.vm().globals().get(slot).ok())
        .unwrap_or_else(|| Value::vec(Vec::new()));

    Ok((value, effects, next_session, next_store, logged_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc as StdArc;
    use std::time::Duration;

    use hola_bytecode::handler::RuntimeContext;
    use hola_bytecode::shared::Shared;
    use hola_compiler::compile_source;
    use hola_system::{ConsoleHost, MemoryConsole};

    fn app_with_console(console: Shared<MemoryConsole>) -> Arc<App> {
        let compiled = compile_source(r#"Program { ConsoleOut { text: "hi" } }"#)
            .expect("the source should compile");

        Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the app should assemble"),
        )
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn runs_a_program_to_completion() {
        let console = Shared::new(MemoryConsole::new());
        let app = app_with_console(console.clone());

        let value = execute(app, CancelFlag::new(), Limits::default())
            .await
            .expect("the program should run");

        assert!(value.is_unit(), "{value:?}");
        assert_eq!(console.borrow().unwrap().output(), "hi\n");
    }

    #[tokio::test]
    async fn a_spent_budget_is_reported_as_its_own_error() {
        let app = app_with_console(Shared::new(MemoryConsole::new()));

        let error = execute(app, CancelFlag::new(), Limits::budget(0))
            .await
            .expect_err("no instruction may run");

        assert!(matches!(error, ExecError::Budget), "error: {error}");
        assert!(error.to_string().contains("budget"), "{error}");
    }

    #[tokio::test]
    async fn a_cancelled_execution_is_reported_as_its_own_error() {
        let app = app_with_console(Shared::new(MemoryConsole::new()));

        let cancel = CancelFlag::new();
        cancel.cancel();

        let error = execute(app, cancel, Limits::default())
            .await
            .expect_err("a cancelled execution has no value");

        assert!(matches!(error, ExecError::Cancelled), "error: {error}");
        assert!(error.to_string().contains("cancelled"), "{error}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_which_returns_a_future_is_waited_for() {
        use hola_bytecode::any_obj::AnyObj;
        use hola_bytecode::handler::FunctionHandler;
        use hola_bytecode::host::HostCtx;
        use hola_bytecode::inst::{Address, Output};
        use hola_bytecode::stack::Stack;
        use hola_vm::Future;

        /// A command which is not ready when it returns: exactly what a network
        /// object looks like to the machine.
        fn fake(
            stack: &mut Stack,
            _: Address,
            _: usize,
            out: Output,
            _: &dyn HostCtx,
        ) -> Result<(), VmError> {
            let future = Future::from_host(async move { Ok(Value::string("async!")) });

            stack
                .store(out, Value::any(AnyObj::new(future)))
                .map_err(VmError::from)
        }

        let console = Shared::new(MemoryConsole::new());

        let compiled = compile_source(
            r#"Program {
                Fake { into: "line" }
                ConsoleOut { text: {{ locals.line }} }
            }"#,
        )
        .expect("the source should compile");

        let app = Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                ConsoleHost::new(console.clone()).install(context);
                context.function(["Fake"], FunctionHandler::new("Fake", 1, fake));
            })
            .expect("the app should assemble"),
        );

        let value = execute(app, CancelFlag::new(), Limits::default())
            .await
            .expect("the program should run");

        assert!(value.is_unit(), "{value:?}");
        assert_eq!(console.borrow().unwrap().output(), "async!\n");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn blocking_work_leaves_the_worker_free() {
        use hola_bytecode::handler::FunctionHandler;
        use hola_bytecode::host::HostCtx;
        use hola_bytecode::inst::{Address, Output};
        use hola_bytecode::stack::Stack;

        /// A command which takes a while and must not do it on the worker.
        fn slow(
            stack: &mut Stack,
            _: Address,
            _: usize,
            out: Output,
            host: &dyn HostCtx,
        ) -> Result<(), VmError> {
            let work = Box::new(|| {
                std::thread::sleep(Duration::from_millis(100));
                Ok(Value::string("slow"))
            });

            let value = host
                .blocking(work)
                .ok_or_else(|| VmError::host("no blocking executor"))?;

            stack.store(out, value).map_err(VmError::from)
        }

        // One worker: anything which runs inline leaves no thread for the
        // ticker, so a tick proves the work was handed off.
        let ticks = Arc::new(AtomicUsize::new(0));

        let ticker = {
            let ticks = Arc::clone(&ticks);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    ticks.fetch_add(1, Ordering::Relaxed);
                }
            })
        };

        let console = Shared::new(MemoryConsole::new());

        let compiled = compile_source(
            r#"Program {
                Slow { into: "line" }
                ConsoleOut { text: {{ locals.line }} }
            }"#,
        )
        .expect("the source should compile");

        let app = Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                ConsoleHost::new(console.clone()).install(context);
                context.function(["Slow"], FunctionHandler::new("Slow", 1, slow));
            })
            .expect("the app should assemble"),
        );

        execute(app, CancelFlag::new(), Limits::default())
            .await
            .expect("the program should run");

        ticker.abort();

        assert_eq!(console.borrow().unwrap().output(), "slow\n");

        let ticks = ticks.load(Ordering::Relaxed);
        assert!(ticks > 0, "the worker was held for the whole blocking call");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cancellation_raised_from_another_thread_is_seen() {
        let console = Shared::new(MemoryConsole::new());

        // The console is only written by the program, so the program has to
        // reach the handler for this to be observable: a cancelled execution
        // never gets there.
        let app = app_with_console(console.clone());

        let cancel = CancelFlag::new();
        let handle = cancel.clone();

        let raised = StdArc::new(tokio::sync::Barrier::new(2));
        let raiser = {
            let raised = StdArc::clone(&raised);
            tokio::spawn(async move {
                raised.wait().await;
                handle.cancel();
            })
        };

        // Raise the flag before the execution starts, from the other task.
        raised.wait().await;
        raiser.await.expect("the raiser should not panic");

        let error = execute(app, cancel, Limits::default())
            .await
            .expect_err("cancelled before it started");

        assert!(matches!(error, ExecError::Cancelled), "error: {error}");
        assert_eq!(console.borrow().unwrap().output(), "");
    }
}
