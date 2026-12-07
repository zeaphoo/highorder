# hola_vm 设计说明

`hola_vm` 是 **rune runtime 的 std 版移植**：命名、分层、栈语义、halt 状态机、
错误模型逐条对齐 `workspace/actforce/rune`。

- 架构与契约：[`docs/hola/vm-architecture.md`](../../docs/hola/vm-architecture.md)
- 分阶段任务与验收：[`docs/hola/vm-migration.md`](../../docs/hola/vm-migration.md)
- async / stream / generator / select：[`docs/hola/vm-async.md`](../../docs/hola/vm-async.md)

## 当前状态

| 层 | 状态 |
|---|---|
| `hola_core` | `Hash`/`Protocol`/`Span`/`Type`/`Hasher`（与 rune-core 同算法） |
| `hola_bytecode` | `Inst`（`Copy`，55 条 `Kind`）/`Unit`（函数表、入口表、静态字符串、常量池、全局槽、debug info）/`Value`（Inline + AnyObj）/`Stack`（帧相对）/`VmError`/`FunctionHandler`+`RuntimeContext` |
| `hola_vm` | `Vm`（`ip`/`stack`/`call_frames`/`globals`/`worklist`）+ `VmHalt` + 调用帧 + 函数值 + 预算 + 诊断钩子 |
| `hola_compiler` | AST → 新 `Unit`：帧相对槽位、内联字面量、`Allocate` 前导回填、`/` 两侧加宽为 float |
| `hola_system` | `ConsoleOut`/`ConsoleInput` 注册为 handler（`ConsoleHost::install`） |

**已删除**（P1 结束时）：旧 `OpCode`/`Module`/`Host`/`Value` 契约、`vm_core.rs`
单文件执行器、`formatter.rs`（`Format` 现由 `hola_vm::format` 处理）、旧 examples。

P2（已并入）：`Panic`/`PanicReason` 值类型、`Kind::Try` 重抛、`Vm::unwind`
（逐帧 `dismantle` + 调用点 trace + 机器复位）、`VmError.location`（对象树路径）、
编译器逐指令记录位置、HOLA `/` 的 float 除零报错。

P3（已并入）：`ProtocolCaller` + 内置协议（`hola_bytecode::protocol_impl`）、
`IndexGet`/`IndexSet`/`Neg`/`Try` 走协议、`Iter`/`Opt` + `INTO_ITER`/`NEXT`、
`CallAssociated`/`LoadInstanceFn`、编译器 `&&`/`||` 短路 lowering。

P4（已并入）：`Closure`/`Environment`、`Function` 闭包变体（捕获集作为隐藏的
最后一个实参）、`Function::call`（宿主回调）、跨机调用（嵌套机器）、
`MissingEnvironment` 错误。

P5（已并入）：`Future`/`Stream`/`Generator`/`Select`、`Awaited`、
`VmExecution`/`VmResume`/`VmOutcome`、`VmHalt::{Yielded, Awaited}`、
`op_await` 的 `splice_call` 快路径、`Call::{Async, Stream, Generator}`。

## 下一阶段（P6）

- 语言层接入决策（`docs/hola/vm-async.md` 的 A/B/C）：编译器在何处插
  `Await`/`Yield`/`Closure`，`Foreach`、`Query` 等命令对象如何 lowering。
- 诊断栈打磨：`DebugInfo` 的 span 表（AST 补位置后）、错误链里的函数名。
- 语料与基准：`crates/hola_vm/tests/programs/*.hola` golden 输出、
  `benches/{fib,loop,object}.rs`。
- `splice_call` 的边界：在 `Isolated` 帧内 await（宿主重入）的语义。

## 迁移期约定

1. 每个阶段合并前必须 `cargo test --workspace` 全绿，并勾掉
   `vm-migration.md` 中该阶段的验收项。
2. 新增/修改 `Kind` 需要同步 `vm-architecture.md` §4 与 `Inst` 的 `Display`。
3. 与 rune 的差异只能来自 `vm-architecture.md` §6 的清单。
