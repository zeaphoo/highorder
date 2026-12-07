# Hola VM 的 async / stream / generator / select

> **状态（P5 已完成，§3 已定稿）**：本文 §1 的组件与 §2 的三种来源都已实现并有
> 测试（`crates/hola_vm/tests/vm_p5.rs`）。§3 的语言层接入**已定：方案 A；
> 并发一律由系统命令的一个 `Future` 表达（无 `spawn`/fiber/`Select` 语法）**，
> 见下方「§3 定稿」。实现细节见 `vm-migration.md` 的 P5 与 P8 两节。

> 前提：**VM 与字节码层完整支持 rune 的异步机制**，但 HOLA 语言层不会出现
> `async`/`await`/`yield` 关键字。本文说明两件事：
> ① VM 层要移植什么（已定）；② 语言层如何“触发”这些机制（待定稿，可单独讨论）。
>
> 依赖：[vm-architecture.md](./vm-architecture.md)。

## 1. VM 层组件（照抄 rune，无 HOLA 特化）

| 模块 | 内容 | rune 对应 |
|---|---|---|
| `vm_halt.rs` | `VmHalt::{Exited, Limited, Yielded(Option<Address>, Output), Awaited(Awaited), VmCall(VmCall)}` | 同 |
| `awaited.rs` | `Awaited::{Future(Future, Output), Select(Select, Output)}` + `poll(cx, vm)` | 同 |
| `vm_call.rs` | `VmCall{call, context, unit, globals, out}` + `into_execution`/`build_vm` | 同 |
| `call.rs` | `Call::{Immediate, Async, Stream, Generator}` + `call_with_vm` | 同 |
| `future.rs` | `Future`（vtable: `poll/drop/dismantle/is_unstarted/take_vm`）+ `from_execution` + `SelectFuture` | 同 |
| `stream.rs` | `Stream`（`next() -> Result<Option<Value>, VmError>`） | 同 |
| `generator.rs` | `Generator`（`next`/`resume`，`GeneratorState::{Yielded,Complete}`） | 同 |
| `select.rs` | `Select`（`FuturesUnordered`；若不引 `futures-util` 则手写轮询） | 同 |
| `vm_execution.rs` | `VmExecution{vm, state, states}`、`VmResume`、`VmOutcome::{Complete,Yielded,Limited}` | 同 |
| `vm.rs` | `op_await`/`op_select`/`op_yield`、`call_offset_fn`（`Call::Async` → `Future`）、`splice_call` | 同 |
| `budget.rs` | 每指令计数，耗尽 → `VmHalt::Limited` | 同 |

**四个不变量**（移植时最容易漏，缺一个异步就会退化成“假异步”）：

1. `Call::Async` 的字节码函数**不直接执行**，而是被包成 `Future::from_execution`
   （或未启动时经 `take_unstarted_vm` + `splice_call` 拼成本帧）。
2. `Inst::Await` 的结果是 `VmHalt::Awaited`，由驱动方 poll，完成后 `store(out, value)`
   并继续同一条 `ip`。
3. `Inst::Yield` 返回 `VmHalt::Yielded(Some(恢复点 addr), out)`，`Ip` 停在 yield 之后。
4. `Vm` 的状态（栈/帧/globals）必须活在 `VmExecution` 里可跨 poll 保存，
   而不是存在于 Rust 栈上。

## 2. 三种“异步来源”（供给面）

| 来源 | 注册方式 | 说明 |
|---|---|---|
| 字节码函数 | `UnitFn::Offset { call: Call::Async/Stream/Generator }` | 编译器/对象模型决定该函数体的调用约定 |
| 宿主函数 | handler 直接 `stack.store(out, Value::from(Future::new(async { … })))` | 无宏：`FunctionHandler::new(arity, f)`，f 内部自行构造 `Future` |
| 宿主流/生成器 | handler 直接 push `Value::from(Stream::new(iter))` / `Value::from(Generator::new(...))` | 宿主侧迭代器无需字节码 `Yield` |

> 关键点：`Call::Async` 属于**函数元数据**，不是语言关键字。rune 里由
> `async fn` 的宏生成，HOLA 里由「host 注册时声明」或「对象编译时决定」提供。

## 3. 三种“消费方式”（语言层，待定稿）

VM 侧三种方案完全相同，区别只在**编译器在哪儿插 `Inst::Await` / `Inst::Yield`**。

### 方案 A（推荐）：取值点自动 await

- 编译器把每个 `Call*` 的结果视为“可能未就绪”，在其后插一条 `Await`。
- `op_await` 契约（唯一 HOLA 特化）：`value` 不是 `Future`/`Stream` 时**原样透传**，
  即 `Inst::Await` 同时充当 “wait if needed”。
- 语义：**表达式求值必须产出值 ⇒ 自动等待**，与 HOLA “声明式文档 + 表达式取值”
  天然一致；语言层无任何新语法。

```text
{{ http.get("/x").body }}     编译为:
   Call http.get → Await → ObjectIndexGetAt(body)
```

### 方案 B：对象化入口

- 语言层用对象表达：`Await { value: {{ ... }} }`、`For { tasks: [...] }`、
  `Foreach { items: {{ ... }}, body: ... }`；编译器 lowering 成
  `Await`/`Yield`/`IterNext`/`Select`。
- 优点：零新语法、显式、符合 `docs/hola/design.md` 的“一切都是对象”。
- 缺点：每个异步点都要包一层，表达式里不能自然出现 remote 调用。

### 方案 C：future 是一等值

- 不插 await；任何算子/索引/协议遇到 `Future` 值就“消耗即等待”。
- 等价于 A 但插点分散在几十个算子里，错误位置更差，不推荐。

**建议**：VM 先按 rune 全量落地；语言层用 A 作为默认。B 里的 `For`/`Foreach`
不再承担“并行”职责——并行改为**一个系统命令内部的 `join`**（见下）。

### §3 定稿（P8 起执行）

**方案 A 是唯一入口**，并配三条硬规则：

1. **编译器在每个命令 `Call` 后固定插一条 `Await`**（不按被调方区分——语言层
   没有 async 标记，任何命令都可能返回未就绪的值）。VM 侧 `op_await` 是
   **「按需等待」**：非 `Future` 原样写回、`Future` 才挂起或 splice。
   代价是每条命令多一条指令（同步命令上是一次 `store`），换来零语法负担。
2. **一次 `run()` 内严格串行**：`await` 只让出，不并发。**driver 层禁止用
   `join!`/`select!` 偷偷并发**，否则 `design.md` §3 的「按对象子节点顺序执行」
   就不成立了。
3. **并发不是语言概念，而是系统命令的内部实现**：语言层没有 `spawn`/`task`/
   `Race` 语法，编译器**不产出** `Inst::Select`。要并行做事就写一个命令
   （如 `Fetch { sources: [...] }`），它的 handler 里 `join_all`，对外返回
   **一个** `Future` —— VM 只等一次，`locals` 的可见性不变。
   `Select`/`Inst::Select`/`Awaited::Select` **保留为 VM 能力**（已实现、有测试），
   但当前没有语言层消费者；若长期无人使用可删（见 §6 A8）。

### 并发去哪了：一个命令 = 一个 Future

| 写法 | 语言层看到的 | 实际发生 |
|---|---|---|
| `HttpGet { url: ... }` × 5，逐个写 | 5 次等待 | 串行，延迟相加 |
| `Fetch { sources: [ ... ] }` | **1** 次等待 | handler 内部 `join_all`，5 个请求并行 |

好处是两件事同时成立：**文档顺序仍是执行顺序**（`design.md` §3 不变），
**并发度是系统模块可调的实现细节**（限流、重试、超时都在 handler 里，与 VM 无关）。

> **不做的反例**：把 `Parallel { ... }`/`Race { ... }` 对象 lowering 成
> `Inst::Select`。那会把并发变成语言语义，重新引入「两条流同时写 `locals`」
> 与「结果依赖调度顺序」的问题（`vm-architecture.md` §6 #31）。

配套契约（与 `vm-architecture.md` §0 一致）：

```rust
// highorder_core::execute —— 全项目唯一的 async driver（P8.9 已落地）
pub async fn execute(app: Arc<App>, cancel: CancelFlag, limits: Limits) -> Result<Value, ExecError>
//   内部：VmExecution::resume().await —— resume 自己就是那个
//   run() → Awaited → .await → run() 的循环
//   Exited → 值；Limited → ExecError::Budget；Cancelled → ExecError::Cancelled
```

- **预算不包在 driver 外面**：它是 `Vm.budget` 字段，随 `VmExecution` 跨
  `await` 存活。任何「`budget::with(n, || async { … })`」的写法都是 bug。
- **取消**：外部（axum 断连 / `timeout` / 关停）通过 `Vm.cancel` 置位；
  指令循环与原生循环在同一个检查点看到它，返回 `VmHalt::Cancelled`。
- **阻塞命令不能占 worker**：`ConsoleInput`/文件/同步 DB 驱动必须在 `hola_system`
  里用 `spawn_blocking` 或 async 版本，返回一个 `Future` 值。

### `yield` 的语法制面

- VM 保留 `Yield`/`YieldUnit`；语言层只要能产生 `Stream`/`Generator` 的对象：
  `Stream { ... }` / `Gen { ... }`（body 编译成 `call = Call::Generator` 的函数，
  内部按需插 `Yield`）。
- 是否允许用户写惰性序列、以及 `yield` 用什么对象表达，**属于语言设计议题**，
  与 VM 无关，可后议。

### `select` 的来源（VM 能力，当前无语言层消费者）

- `Inst::Select` 需要栈上已备好 futures 数组。**语言层不产出它**（§3 定稿）；
  保留给未来的宿主能力（例如一个系统命令需要“先完成者胜”时，可自行在
  handler 里做，或用 `Select` 值）。
- 语义仍按 rune：谁完成就把对应下标写回（`Inst::Select` 的 `(usize, Value)`
  结果 → 用于跳转/取值），第一个完成者胜。
- 若长期无人使用，可连同 `Select`/`Awaited::Select` 一起删（§6 A8）。

## 4. 三种驱动方式

| 宿主 | API | 行为 |
|---|---|---|
| **服务端（默认）** | `highorder_core::execute(Arc<App>, CancelFlag, Limits)` | 唯一的 tokio driver；`Awaited` → `.await` → 再 `run()`；把 `Limited`/`Cancelled` 分成两个 `ExecError` |
| 同步（CLI/测试） | `Vm::complete()` | 遇到 `Awaited` 报 `VmErrorKind::Halted{Awaited}`；纯同步脚本正常跑 |
| WASM / 自定 executor | `VmExecution::resume().poll(cx)` | 逐次 poll；`VmResume` 只实现 `std::future::Future`，`hola_vm` 不依赖 tokio |
| 流式消费 | `Stream::next()` / `Generator::next()` | 同步拉取；内部 `resume().complete()` |

> `Vm::async_complete()` 保留给测试与嵌入场景；生产路径走第一行的 driver，
> 因为只有它知道该把取消令牌、租户配额和 trace span 装进哪里。

## 5. 与现有 HOLA 规范的两处冲突（必须先解决）

1. `docs/hola/expressions.md` §7：**“表达式是纯计算，不能调用有副作用的操作”**。
   `Call::Async` 天然带副作用（网络/IO）。
   → 建议：表达式层只允许 `Immediate` + 只读 `Async`（GET/查询）；写操作只能在
   command/action 层（`Program` 的命令序列）出现。需要写进语言规范。
2. `docs/hola/io-objects.md` §8.1 目前写的是“暂时不要照搬 async/generator/select”。
   → 本文件取代该条：**VM 层照搬，语言层择机接入**（M3 定稿）。

## 6. 待定稿清单（可单独讨论）

| # | 问题 | 备选 | 默认倾向 |
|---|---|---|---|
| A1 | 语言层消费方式 | A / B / A+B | ✅ **A 是唯一入口；B 不再承担并行职责**（§3 定稿） |
| A2 | `Await` 对非 Future 是否透传 | 透传 / 报错 | ✅ 透传（方案 A 前提） |
| A3 | 表达式层是否允许副作用 async | 允许只读 / 全禁 / 全允许 | 允许只读 |
| A4 | 是否需要用户可写 `yield`（惰性序列） | 需要 / 不需要 | 不需要，`Stream` 由 host 提供 |
| A5 | `select` 的语义：返回首个完成值 / 全部结果 | 首个 / 全部 | 首个（rune 语义） |
| A6 | WASM 下是否需要 `Send` 的 VM | 需要 / 不需要 | ✅ **需要**：`Vm`/`Value` 一律 `Send`（`vm-architecture.md` §0） |
| A7 | 取消/超时（rune 无内建） | host 层实现 / VM 内建 | ✅ **VM 内建检查点**：`Vm.cancel` + `VmHalt::Cancelled`（drop 作为兜底） |
| A8 | 是否需要 fiber / `spawn` / task 句柄 | 需要 / 不需要 | ❌ **不做**：并发由系统命令的一个 `Future` 提供；`Inst::Select` 保留但无语言层消费者 |
