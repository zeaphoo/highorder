# Hola VM 迁移计划（rune 架构对齐）

> 依据 [vm-architecture.md](./vm-architecture.md)。每个阶段都有**可验收**的
> 目标；阶段内任务按提交粒度拆分，每个任务都能单独 `cargo test` 通过。

## 进度

| 任务 | 状态 |
|---|---|
| P0.1 `hola_core`（Hash/Protocol/Span/Type/Hasher） | ✅ |
| P0.2 `inst.rs`（`Inst`/`Kind` 55 条 → 54 条 + `Display` + `Inst: Copy`） | ✅ |
| P0.3 `unit.rs` + `unit/storage.rs`（含 `ConstValue` 常量池） | ✅ |
| P0.4 `stack.rs`（帧相对、`store` 经 worklist、越界报错） | ✅ |
| P0.5 `value/` + `shared` + `any_obj` + `dismantle`（共享 + 守卫 + 迭代析构） | ✅ |
| P0.6 `error.rs` / `handler.rs`（含状态化 handler） | ✅ |
| P0.7 legacy 移出并**删除**（不再需要 shim） | ✅ |
| P1 `vm.rs` + 调用帧 + 函数表 + 指令集 + 编译器切换 | ✅ |
| P2 `Panic` 值 + 帧回卷 + 错误调用链 + 对象树位置 | ✅ |
| P3 协议派发 + 内置协议 + 迭代 + 关联调用 + 短路 | ✅ |
| P4 闭包（捕获集进 `Function` 值）+ 宿主回调 + 跨机调用 | ✅ |
| P5 async 家族（future/stream/generator + `VmExecution`；`select` 已在 P8 删除） | ✅ |
| P6-a VM 测试框架（`tests/common`）+ 指令级独立测试（26 个） | ✅ |
| P6-b Miri（197 个用例零 UB）+ `scripts/miri.sh` + CI | ✅ |
| P6-c 属性测试（8 个属性）+ criterion 基准（7 个用例，基线已建） | ✅ |
| P7 值语义：容器相等/对象键序/IEEE 754 + `try_equal`；`depth.rs` 的两个上限（值遍历 64、执行嵌套 32）；`in` 走机器相等 | ✅ |
| **P8 Send 化 + 去 TLS + `HostCtx` + 取消 + driver + 服务端接入 + `Fetch`** | ✅ |
| P8.14 `Vm` 池化 | ⏸ 先测量（`vm/new+run-empty` = 514ns，暂不值得） |

> **VM 迁移计划到此完成。** `rg thread_local crates` 为空，`hola_vm` 不依赖 tokio，
> 一个请求能在 `tokio::spawn` 里跑完并中途取消。本文剩下的挂账都不是 VM 的事：
> 语言层/平台层的内置对象（`Page`/`Query`/`Foreach`/…）、编辑器支持 spec、
> `Vm` 池化（先测量）。

实现期间确认的细节（与本文的差异都已回写 `vm-architecture.md` 或代码注释）：

- `Shared` 用 `Rc<RefCell>`（`!Send`），对外语义与 rune 的守卫一致。
  **此决定已被 P8.1 推翻**：宿主是 tokio 多线程 runtime，`Value` 必须 `Send`
  （见 `vm-architecture.md` §0）。注意它**不是** `shared.rs` 的局部替换——
  `AnyObj` 存的是 `Shared<dyn Any>`，`Ref<'_, T>` 守卫要跟着锁一起改，
  具体形状（已验证可在 stable 上无 `unsafe` 实现）见 **R14**。
- `Stack::at` 越界返回 `Value::empty()`，需要一个 `static`；用 `AssertSync` 包装
  （rune 同款），`Value` 变成 `Sync` 后删除。
- `AnyObj` 无宏：`AnyObj::new::<T>` 要求 `T: Dismantle`，自动安装析构钩子；
  `with_type_info` 供宿主给类型显式命名（如 `["ConsoleOut"]`）。
- `Kind::Constant` 按内容哈希去重（`ConstValue::const_hash`），无需编译器编造名字。

P1 完成情况（验收项全部满足）：

- 递归 `fib(10)`、嵌套调用、逐帧局部变量、后向跳转循环、容器/索引/字符串/格式化、
  全局槽、函数值（`LoadFn`+`CallFn`）、宿主 handler、错误带 ip、预算限制，
  见 `crates/hola_vm/tests/vm_p1.rs`（19 个用例）。
- 编译器改产新 `Unit`/`Inst`：`examples/*.hola` 输出与迁移前一致。
- legacy 契约与旧 VM 已删除：`hola_bytecode::legacy`、`hola_vm/src/{vm_core,opcode,
  value,host,stack,formatter}.rs`、`hola_vm/examples/*.rs`。
- P3.4（`FunctionHandler` 注册化）提前完成，因为 P1.6 必须端到端跑通。

P1 期间确认的新增偏离（已回写 `vm-architecture.md` §6）：

- `VmHalt` 先只有 `Exited`/`Limited`，P5 再加 `Yielded`/`Awaited`/`VmCall`。
- `Stack::store`（宿主、就地覆盖）与 `Stack::store_with`（VM、经 worklist）分开。
- `FunctionHandler::with_state`：无宏条件下让宿主状态（console）可被 handler 访问。
  **P8.2/P8.7 移除**：改为 `HostCtx` 参数（能力），注册时只捕获进程级依赖。
- 编译器为每个函数补 `Allocate` 前导（帧大小在编译完才知道，用 patch 回填）。

P2 完成情况：

- `Panic`/`PanicReason` 在契约层（`hola_bytecode::panic`），`Panic` 是值
  （`Value` → `AnyObj`），`Kind::Try` 对 panic 值重新抛出。
- `Vm::run` 出错时 `unwind`：逐帧 `pop_stack_top` + `dismantle`，记录调用点
  到 `VmError::trace()`，并把机器复位（`ip=0`、栈空、无帧）→ 同一个 `Vm`
  出错后可继续 `call`（`vm_p2.rs` 覆盖）。
- `VmError` 新增 `location`（对象树路径）+ 既有 `ip`/`span` + `trace`；
  Display 形如 `at Program.ConsoleOut.text (instruction 12): divide by zero`。
- `Unit::DebugInfo` 新增 ip → 对象树路径表，编译器在每条指令上记录
  `Program[.name].<Command>.<property>`（HOLA AST 没有源位置）。
- HOLA 的 `/` 现在对 float 除零也报错（`expressions.md` §5.4），与 rune 的
  IEEE 语义不同，记入偏离。
- `Throw`/`TryCatch` 旧操作码已随 legacy 删除；HOLA AST 没有 throw/try 节点，
  P2.4 的“对齐”落实为：`Kind::Panic`（静态原因）+ `Kind::Try`（重抛 panic 值）
  + 宿主返回 `VmError`，结构化 `on_error` 对象仍属后续语言设计。

P2 新增偏离（已回写 `vm-architecture.md` §6）：

- 诊断用对象树路径而非源跨度（AST 无位置）；`VmError` 因此多一个 `location`。
- `Kind::Try` 在 P2 只处理 panic 值；`Result`/`Option` + `Protocol::TRY` 在 P3。

P3 完成情况：

- `hola_bytecode::protocol_impl`：内置协议实现（`ADD`/`SUB`/…、`PARTIAL_EQ`、
  `LT/LE/GT/GE`、`LEN`、`INDEX_GET/INDEX_SET`、`INTO_ITER`、`NEXT`），
  覆盖 `String`/`Vec`/`Tuple`/`Object`/`Range`。
- `hola_vm::protocol_caller`：`ProtocolCaller` trait，`Vm` 的实现先查
  `RuntimeContext`（宿主可注册/覆盖任意类型的协议），再回落到内置实现；
  `NoVm` 给没有机器的场景（格式化/诊断）用。
- `vm/ops.rs` 只剩数字快速路径，其余运算（字符串、列表、宿主类型）全部走协议；
  `vm.rs` 里不再有按 `(Value, Value)` 分派的运算 match。
- `IndexGet`/`IndexSet` 改为协议派发（`null` 传播仍在 VM 前置判断）；
  `Neg`/`Try` 也接协议（`NEG`/`TRY`）。
- 迭代：`Value::iter` + `Iter`/`Opt` 值类型，`INTO_ITER`/`NEXT` 协议，
  `Kind::IterNext` 按 rune 语义读 `Opt` 决定是否跳出循环。
- 关联调用：`Kind::CallAssociated` 解析 `associated_function(type, hash)`，
  先查单元/上下文，再回落协议；`Kind::LoadInstanceFn` 产出 `Type`，
  `CallFn` 对 `Type` 值按关联函数派发。
- 编译器：`&&`/`||` 改为短路 lowering（前置标签 + 回填跳转），`false && (1/0)`
  与 `true || (1/0)` 不再求值右侧。

P3 验收：`crates/hola_vm/tests/vm_p3.rs` 12 个用例（宿主类型协议、覆盖内置、
内置协议索引/比较/加法、迭代循环与空集合、`IterNext` 缺失 `Opt` 的报告、
`LoadInstanceFn`+`CallFn` 派发、嵌套值析构），加上 `highorder_core` 的短路
端到端测试与 `hola_compiler` 的跳转存在性测试。

P3 新增偏离（已回写 `vm-architecture.md` §6）：

- 协议实现目前只有两条通道：宿主 `FunctionHandler` 注册 与 内置实现；
  字节码函数实现协议（rune 的 `impl` 块）留到有用户自定义类型时。
- `IterNext` 的 `Opt` 由 `NEXT` 协议产生；`Foreach` 这类“命令对象”的迭代
  仍由宿主解释（HOLA 的 `Foreach` 是命令，不是语言循环）。

P4 完成情况：

- `Function` 增加闭包变体：`FnOffset` + `environment: Vec<Value>`，
  捕获集作为**隐藏的最后一个参数**（一个元组）传给函数体，与 rune 一致
  （`args` 仍是外部参数个数，`UnitFn.args` 不含环境）。
- `Kind::Closure { hash, addr, count, out }`：校验 `UnitFn.captures`，从栈上
  取走 `count` 个捕获值，构造闭包值。
- `Kind::Environment { addr, count, out }`：把 `count` 个值收成一个元组。
- `Function::call_with_vm`：
  - 同一 `context`/`unit`/`globals` → 快路径（入帧 + 追加环境参数）；
  - 不同 → 建嵌套机器执行（对应 rune 的慢路径；`VmCall` halt 版本留给 P5 的
    异步 `splice_call`）。
- `Function::call(args)` 对外 API：宿主拿到函数值可直接回调（handler 与
  单元函数都支持），`is_closure()`/`arity()`/`call_convention()` 可查询。
- `Kind::Call`/`Vm::call`/`Vm::execute` 拒绝直接调用带捕获的函数
  （`VmErrorKind::MissingEnvironment`），必须经 `Closure` 取值。
- `Dismantle for Function` 把捕获集交给 worklist，闭包链不递归析构。

P4 验收：`crates/hola_vm/tests/vm_p4.rs` 8 个用例（捕获并使用、闭包形状与
宿主回调、缺环境报错、`Environment` 元组、跨机调用、宿主回调闭包、捕获值与
外部共享、按函数 hash 比较）。语言层暂时没有 lambda 语法，这部分是 VM 就绪、
编译器待命（与 async 的处理方式相同）。

P4 新增偏离（已回写 `vm-architecture.md` §6）：

- 闭包的“环境”用一个元组承载（rune 同样用 `OwnedTuple`），捕获访问用
  `TupleIndexGetAt`，而不是给函数体单独开捕获槽。

P6-a 完成情况（测试框架与指令级测试）：

- `crates/hola_vm/tests/common/mod.rs`：唯一一份 `Asm` 装配器（标签/回填、
  槽位、运算、容器、调用、声明、运行、断言），`vm_p1..p5` 全部改用它，删除了
  5 份重复的汇编器与助手。
- 新增 `vm_instructions.rs` 26 个指令级用例（`Store` 全变体、`Constant`、
  元组/对象/索引/范围、全局槽、`StringConcat`/`Format`、复合赋值、算术错误
  矩阵、位运算/移位边界、类型测试与转换、`JumpIfNull`/`Not`/`Neg`、
  `CallOffset`、未实现指令报错、300 层递归、`Vm::clear` 复用、诊断、零预算、
  未分配帧写入报错、参数共享、空列表）。
- `Vm::GlobalGet` 对“声明了但没赋值”的槽现在读一次就缓存 `null`，宿主检查
  globals 时不再看到 `empty`（与文档 §5.2 一致）。
- 测试策略与覆盖矩阵见 `docs/hola/vm-testing.md`。

P5 完成情况：

- `VmHalt::{Exited, Limited, Yielded(Value, Output), Awaited(Awaited)}`；`HaltedInfo`
  在契约层，`VmErrorKind::Halted` 让同步驱动报告“需要 poll”。
- `Future`：两种来源 —— 驱动一台机器（`Future::from_execution`）或宿主
  `async` 块（`Future::from_host`），`take_unstarted_vm` 支持 splice。
- `Awaited::Future` + `VmExecution`/`VmResume`/`VmOutcome`：
  `resume()` 是 `Future`，`complete()` 单次同步驱动（等待即报错），
  `async_complete()` 供异步驱动；`ExecutionState::{Initial, Suspended, Exited}`。
- `Vm::op_await`：未启动的执行直接 `splice_call`（不建嵌套机器），否则
  `VmHalt::Awaited`；`op_select` 竞速多个 future；`Yield`/`YieldUnit` 产出
  `VmHalt::Yielded`，驱动记住恢复点（`Suspended(Output)`），下次 `with_value`
  写回该槽。
- `Call::{Async, Stream, Generator}`：调用时构造未启动机器并包装成
  `Future`/`Stream`/`Generator` 值，**不执行**被调函数。
- `Stream`/`Generator`：`next()` 逐次驱动；`Generator::resume(value)` 回传值；
  `GeneratorState::{Yielded, Complete}`；两者都实现 `Dismantle`（丢弃时由 `Vm`
  的析构迭代清栈）。
- 预算与诊断接到驱动上：`budget::with` 对 `Stream::next` 生效（`Limited`），
  `VmResume::with_diagnostics` 能看到 async 体内的宿主调用。

P5 验收：`crates/hola_vm/tests/vm_p5.rs` 11 个用例（async 调用 await 的 splice 路径、
未启动/已启动 future 的两种驱动、pending future 的 `Halted{Awaited}`、
`async_complete`、generator 逐次产出与 `resume(value)`、stream、select 竞速、
预算限制、诊断、async 入口）。

P5 新增偏离（已回写 `vm-architecture.md` §6）：

- 没有 `VmCall` halt：async 调用在 `call_offset_fn` 内直接建好未启动机器并包装成
  future；`splice_call` 在 await 时把未启动机器拼成本帧（rune 用 `VmCall` 让执行器
  建 future 并切换 context/unit，HOLA 暂无跨单元 async 调用场景）。

- `Future` 用 `Box` 擦除而不是裸指针 + vtable（不使用 unsafe）。

## 0. 总览

| 阶段 | 主题 | 主要产出 | 阻塞后续 |
|---|---|---|---|
| P0 | 骨架与契约 | `hola_core`、`Inst/Kind/Unit/Stack/Value` + legacy 适配 | 全部 |
| P1 | 执行模型 | `Vm` + `CallFrame` + 帧相对栈 + 函数表 + 递归 | 全部 |
| P2 | 错误与 panic | `VmErrorKind` + `Panic` + `Try` + 回卷 | P3/P5 |
| P3 | 协议与对象 | `RuntimeContext`/`FunctionHandler`/`Protocol`，删除 `Host` trait | P4/P5 |
| P4 | 闭包与函数值 | `Closure`/`Environment`/`Function`/`CallFn` | P5 |
| P5 | async 家族 | `Future/Stream/Generator`/`VmExecution`/`budget` | — |
| P6 | 打磨 | 诊断、debug info、语料/基准 | — |

## P0 骨架与契约

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P0.1 | 新建 `hola_core`：`Hash`（XxHash64 + `type_hash([..])`）、`Protocol` 常量表、`Span`、`TypeHash` | `crates/hola_core/src/{lib,hash,protocol,span}.rs` | `Hash::type_hash(["ConsoleOut"])` 稳定，跨进程一致（写死断言） |
| P0.2 | `inst`：`Address`/`Output`/`Inst`/`InstValue`/`Kind`（55 条）+ 全部 `InstOp/*{Op}` 枚举 + `Display`（反汇编）；断言 `Inst: Copy`、`size_of::<Inst>() <= 48` | `crates/hola_bytecode/src/inst.rs` | 编译期 `static_assert(Inst: Copy)`；`Inst` 的 `Display` 与原 `formatter` 输出可对照 |
| P0.3 | `unit`：`Unit`/`Logic`/`UnitFn`/`Call`/`ArrayUnit` + `translate`/`instruction_at`；`Module` 别名 | `crates/hola_bytecode/src/unit.rs`、`unit/storage.rs` | 手写 3 条指令的 `Unit`，`instruction_at` 往返正确 |
| P0.4 | `stack`：`Stack{stack,top}` + `at/slice_at/store/swap_top/pop_stack_top/drain/resize` + `StackError/SliceError/StoreError` | `crates/hola_bytecode/src/stack.rs` | 越界全部报错；`store` 覆盖旧值时旧值进 worklist |
| P0.5 | `value`：`Value{Repr}`、`Inline`（含 `Null`）、`AnyObj`+vtable、`Shared`+`Ref/Mut` 守卫、`Object`、`Vec`、`Dismantle/Worklist` | `crates/hola_bytecode/src/{value,shared,object,vec,dismantle}.rs` | 守卫并发/别名测试；`Value` clone 不深拷贝（用 `Arc::strong_count` 断言） |
| P0.6 | `error`/`handler`：`VmError`/`VmErrorKind`（先 40 条）、`FunctionHandler`、`RuntimeContext` | `crates/hola_bytecode/src/{error,handler}.rs` | handler 能被 `RuntimeContext` 按 `Hash` 查到并调用 |
| P0.7 | legacy 适配：旧 `OpCode`/`Program`/`Host` 整体搬进 `hola_bytecode::legacy`，旧 VM 循环只改引用路径；删掉 `hola_vm/src/{opcode,value,host}.rs` | `hola_bytecode/src/legacy/`、`hola_vm/src/lib.rs` | `cargo test -p hola_vm` 27 个测试全绿，现有 `Program` 示例输出不变 |

**P0 完成判据**：新契约全部就位、旧行为零回归、`apps/` 无需改动。

## P1 执行模型

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P1.1 | `Vm` 结构 + `run(diagnostics) -> VmHalt` + `budget` stub；`vm_core.rs` 拆成 `vm.rs` + `vm/ops.rs` | `hola_vm/src/{vm.rs,vm/ops.rs}` | 空 `Unit` → `Exited(None)`；`IpOutOfBounds` 正确 |
| P1.2 | `CallFrame` + `push/pop_call_frame` + `op_return_internal` + `splice_call` 占位 | `hola_vm/src/vm.rs` | 两层调用返回后 ip/stack 正确复位 |
| P1.3 | `Store/Copy/Move/Drop/Swap/Allocate/Return/ReturnUnit/Jump/JumpIf/JumpIfNot` | `hola_vm/src/vm/ops.rs` | 每指令单测 |
| P1.4 | `Arithmetic/Bitwise/Shift/Not/Neg/Op{As,Is,IsNot,And,Or}` + `checked_*` | `hola_vm/src/vm/ops.rs` | 溢出/除零错误；`i64::MIN / -1` 走 `Overflow` |
| P1.5 | 函数表：`LoadFn`/`Call`/`CallOffset`（`Unit.functions` + `RuntimeContext` 二级查找） | `hola_vm/src/{vm.rs,call.rs}` | 递归 `fib(10)` 结果正确；缺函数报 `MissingFunction{hash}` |
| P1.6 | `hola_compiler` 改造：slot 改帧相对、字面量改 `Store`、跳转改相对、`Program.x` 变函数入口 | `hola_compiler/src/compiler.rs` | `examples/` 与 `docs/hola/examples/` 全部输出不变 |

**P1 完成判据**：能跑递归函数、局部作用域/遮蔽、嵌套调用；fib 基准可跑
（性能不作为判据）。

## P2 错误与 panic

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P2.1 | `VmErrorKind` 收敛（`Stack/Slice/BadInstruction/BadJump/Panic/MissingFunction/…`）+ `VmError::with_vm` 附 ip/span | `hola_vm/src/vm_error.rs` | 错误 `Display` 含对象树路径与指令位置 |
| P2.2 | `Panic` 值 + `Inst::Panic` + 帧回卷（`pop_call_frame` + `dismantle_to`） | `hola_vm/src/{panic.rs,vm.rs}` | 未捕获 panic 不脏栈；`local_stack` 概念彻底消失 |
| P2.3 | `Inst::Try` + `Protocol::TRY` + `ControlFlow` | `hola_vm/src/{vm.rs,control_flow.rs}` | `try/catch` 能命中，catch 后继续执行 |
| P2.4 | HOLA 的 `Throw/TryCatch` 语义对齐（`Throw` → `Panic`，`TryCatch` → `Try`） | `hola_compiler` | 编译器侧生成 `Panic`/`Try`，错误对象可取 |

## P3 协议与对象

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P3.1 | `Protocol` 常量（`GET/SET/INDEX_GET/INDEX_SET/ADD…GE/NEXT/ITER/TRY/DISPLAY/FMT`）+ `ProtocolCaller` | `hola_vm/src/{protocol,protocol_caller}.rs` | 协议按 `Hash::associated_function` 解析 |
| P3.2 | `call_instance_fn`/`try_call_protocol_fn` 替换 VM 内所有 `match (Value, Value)` | `hola_vm/src/vm.rs` | VM 里搜不到按类型分派的二元运算 match |
| P3.3 | `Value::String/Vec/Object/Range` 的协议实现（含 `Display`/`Format`） | `hola_vm/src/runtime/` | `"a"[0]`、`[1,2][0]`、`obj["k"]`、字符串比较全部通过协议 |
| P3.4 | `Function`/`FunctionHandler` 注册化 + 删除 `Host`/`NoopHost`/`HostError`；`hola_system` 改写 | `hola_vm/src/function.rs`、`hola_system/src/*` | `ConsoleOut`/`ConsoleInput` 走 handler 注册；`hola_system` 不再依赖 `hola_vm` |
| P3.5 | `IterNext` + `Iterator`/`Option` + `Foreach` 真迭代 | `hola_vm/src/iterator.rs` | `Foreach` 逐元素执行，空集合正确跳过 |

## P4 闭包与函数值

| # | 任务 | 验收 |
|---|---|---|
| P4.1 | `Closure`/`Environment` + `Function::from_vm_closure`（捕获集进 `Value` 的 Any） | 闭包捕获外部变量并调用 |
| P4.2 | `CallFn` + `Function::{FnHandler,FnOffset,FnClosureOffset}` 三分支 | 函数作为值传递、作为参数回调 |
| P4.3 | `Function` 对外 API（`call`/`call_with_vm`）供宿主使用 | 宿主拿到 `Function` 值能回调 |

## P5 async 家族

见 [vm-async.md](./vm-async.md)。

| # | 任务 | 验收 |
|---|---|---|
| P5.1 | `VmHalt::{Yielded,Awaited,VmCall}` + `Awaited` + `op_await` | `Await` 一个 `Future` 能暂停并在下次 `resume` 继续 |
| P5.2 | `Future` + `from_execution` + `take_unstarted_vm` + `splice_call` | `await` 未启动的 async 调用不嵌套 VM |
| P5.3 | `VmExecution`/`VmResume`/`VmOutcome` + `Vm::complete`/`async_complete` | 同步模式遇 await 报 `Halted{Awaited}`；async 模式跑完 |
| P5.4 | `Stream`/`Generator` + `Yield`/`YieldUnit` + `GeneratorState` | 逐次 yield / 流式取值 |
| P5.5 | ~~`Select` + `Inst::Select`~~ | **P8 删除**：没有生产者，见 `vm-async.md` §3 定稿 |
| P5.6 | `budget` + `VmDiagnostics` | 死循环在预算内 `Limited`；弃用函数被记录 |
| P5.7 | `Call::{Async,Stream,Generator}` 在 `call_offset_fn` 生效 | 字节码 async 函数调用返回 `Future` |

## P6 打磨

- `DebugInfo`/span 表 + 诊断栈（错误链：哪次调用、哪条指令、哪个对象属性）。
- `Dismantle/Worklist` 完整实现（深值/未 await Future 链的迭代式析构）。
- 语料：`crates/hola_vm/tests/programs/*.md`（golden 输出），对照移植 rune
  `tests/*.rs` 的等价用例。
- 基准：`benches/{fib,loop,object}.rs`，记录 P1/P3/P5 前后数据。
- 一致性：`docs/hola/expressions.md` §5 语义表逐条对应一个测试。

## P8 Send 化、去 TLS、宿主能力接口（已完成）

> 依据 `vm-architecture.md` §0（运行时模型）。这一轮**不新增语言能力**，只把 VM
> 从“可嵌入的同步解释器”改成“tokio 任务的执行引擎”。
> 前置约束：P8.1–P8.3 完成后才能落 P8.9（driver），否则 future 拿不到 `Send`。

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| **P8.0** ✅ | `Shared` 路线：**(b) 安全 Rust** 已实现（`Arc<RwLock>` + 投影守卫，`parking_lot`），数据见 R14 | `hola_bytecode/src/{shared,any_obj}.rs` | 公开 API 与今天一致；`Value` 仍 `!Send`（`dyn Any` 未加 `Send` 界）——这正是 P8.1/P8.2 要接的后半段；`cargo test --workspace` 全绿；bench 数据见 R14 |
| **P8.1** ✅ | `Shared<T> = Arc<RwLock<T>>`（`parking_lot`）+ 投影守卫 `Ref`/`Mut`；擦除类型改为 `dyn Any + Send + Sync`；`AnyObj::new`/`Value::with_type_info` 加 `Send + Sync` 界 | `hola_bytecode/src/{shared,any_obj,value/mod}.rs` | `const _: () = assert_send::<Value>()` 编进库里；借用冲突仍报 `AccessError`；`cargo test` 全绿（85 个 bytecode 用例含 5 个新并发用例） |
| **P8.2** ✅ | `Globals` = `Shared<Vec<Value>>`；`Call::Stateful` = `Arc<dyn Fn + Send + Sync>`；`FunctionHandler::with_state` 从 `Rc<RefCell<S>>` 改成 `Shared<S>`（`S: Send + Sync`）；`ConsoleHost` 同步跟进 | `hola_vm/src/globals.rs`、`hola_bytecode/src/handler.rs`、`hola_system/src/host.rs` | `assert_send_sync::<RuntimeContext>()`/`<Globals>()` 编进库里；`hola_system`/`highorder_core` 的用例改用 `Shared` |
| **P8.3** ✅ | `Future::from_host` 要求 `Send`，host future 包一层 `Mutex` 使 `Future: Sync`；`VmDiagnostics: Send`（诊断器的借用要跟着执行跨线程）；`Vm`/`VmExecution`/`Stream`/`Generator`/`Select` 断言 `Send` | `hola_vm/src/{future,vm_diagnostics,lib}.rs` | `tokio::spawn` 里跑完整一次执行的多线程用例（`highorder_core::app`）；bench 与 P8.0 持平：`object` 2.467ms / `iter` 28.9µs / `arith` 1.370ms |
| **P8.4** ✅ | `Budget` 变成 `Arc<AtomicUsize>` 句柄放进 `Vm`：`with_budget`/`budget`/`set_budget`；`spawn_vm` **克隆同一句柄**（嵌套机器不能绕过配额）；`Stream`/`Generator`/`Future` 加 `set_budget`；删 `budget.rs` 的 TLS | `hola_vm/src/{vm,budget,stream,generator,future}.rs` | 预算随 `VmExecution` 跨 `await` 保持；嵌套机器共享配额；bench 不变（`arith` 1.366ms）；测试改 `with_budget`/`set_budget` |
| **P8.5** ✅ | 值遍历去 TLS：`Displayer{value,depth}` 承担 `Display`，`Value::try_equal_at`/容器 `try_equal_at` 承担比较；删 `VALUE_DEPTH`/`enter_value`/`value_depth` | `hola_bytecode/src/value/{mod,vec,tuple,object,opt}.rs`、`depth.rs` | 64 层内可比、第 65 层报 `MaxValueDepth`（属性测试覆盖）；格式化在第 65 层读作 `…` 且括号仍闭合 |
| **P8.6** ✅ | 删 `EXECUTION_DEPTH`/`enter_execution`/`MaxExecutionDepth`；跨 unit 的 `Function` 值报 `VmErrorKind::ForeignFunction`（慢路径不再建嵌套机器）；`depth.rs` 只剩 `MAX_VALUE_DEPTH` | `hola_vm/src/function.rs`、`hola_bytecode/src/{depth,error}.rs` | `rg thread_local crates` **为空**；`vm_p4` 的跨机用例改成断言报错；两个「执行深度归零」的旧用例被删/改写（属性已由构造保证） |
| **P8.7** ✅ | `HostCtx`（`global_get`/`global_set`/`consume`/`is_cancelled`，全 `&self`）+ `DetachedHost`；`FunctionHandler::call` 末尾加 `&dyn HostCtx`；`Vm` 侧用 `VmHost`（按字段拆分借用）+ 唯一入口 `call_handler_at`；顺带把 `CancelFlag`（`Arc<AtomicBool>`）放进 `Vm` | `hola_bytecode/src/{host,handler}.rs`、`hola_vm/src/{vm,cancel}.rs`、`hola_system/src/host.rs` | `vm_p1::a_handler_reaches_only_the_capabilities_it_is_given`：声明过的槽可读写、未声明不可达、`consume` 能扣且会拒、取消标志可见；`hola_system` 仍不依赖 `hola_vm` |
| **P8.8** ✅ | `VmHalt::Cancelled` + `HaltedInfo::Cancelled` + `VmOutcome::Cancelled`；run loop 与预算同一检查点看 `Vm.cancel`；`Vm::complete`/`Stream`/`Generator`/`VmExecution::complete` 全部接上 | `hola_vm/src/{vm,vm_halt,vm_execution,stream,generator}.rs`、`hola_bytecode/src/error.rs` | `vm_p1::a_cancelled_machine_stops_and_says_so`：`Vm::call` 报 `Halted{Cancelled}`、驱动看到 `VmOutcome::Cancelled`、未取消的机器照常跑完；`Cancelled` 与 `Limited` 是两个错误 |
| **P8.9** ✅ | 唯一 async driver：`highorder_core::execute(Arc<App>, CancelFlag, Limits)`（**只驱动一个执行**），把 `Awaited` 的 `.await` 循环收敛成一处；`ExecError::{Vm,Budget,Cancelled,Unsupported}` | `crates/highorder_core/src/execute.rs` | 多线程 tokio 用例覆盖：正常跑完、预算为 0 报 `Budget`、预置取消报 `Cancelled`、另一线程置位也能被看到；`cargo tree -p hola_vm \| grep tokio` **为零** |
| **P8.10** ✅ | 方案 A 落地：命令 `Call` 后编译器固定插一条 `Kind::Await`（写回同一槽）；VM 的 `op_await` 改成「**按需等待**」——非 `Future` 原样写回，是 `Future` 才挂起/拼接 | `hola_compiler/src/compiler.rs`、`hola_vm/src/vm.rs` | 编译器用例断言 `Call` 之后是 `Await` 且 `addr`/`out` 同一槽；VM 用例断言非 Future 透传；**端到端**：一个返回 `Future` 的 `Fake` 命令经 `into:` 写入 `locals`，`ConsoleOut` 打出 `async!` |
| **P8.11** ✅ | `HostCtx` 加两个能力：`future(HostFuture)`（构造可等待的值）与 `blocking(BlockingWork)`（把阻塞工作交给执行器）；`BlockingExecutor` trait 由驱动安装（`Vm::with_blocking`）；`highorder_core::TokioBlocking` 用 `spawn_blocking` 实现；`ConsoleInput` 改成返回一个在阻塞池上读行的 `Future`，`ConsoleOut` 保持同步。`FunctionHandler::with_shared` 让 handler 直接捕获 `Shared<C>` 交给 future | `hola_bytecode/src/{host,handler}.rs`、`hola_vm/src/{vm,future}.rs`、`hola_system/src/host.rs`、`highorder_core/src/execute.rs` | `worker_threads = 1` 下：一个 `host.blocking(100ms)` 的命令执行期间，另一个 ticker 任务**仍在跑**（证明工作离开了 worker）；`run_file`/`run_file_with_console` 改成 async 走真实 driver；`examples/echo.hola` 端到端仍正确 |
| **P8.12** ✅ | 服务端接入：`AppState`（一份 `Arc<App>` + 许可 + 限额 + 期限）、`POST /run`、`ServerConfig::with_program` + CLI 位置参数 `INPUT`；每个请求一台机器，`Limited`/`Cancelled`/超时映射成三个不同的状态码 | `crates/highorder_core/src/{state,router,server,config}.rs`、`crates/highorder/src/main.rs` | 真实 `curl -X POST /run` 跑通（`Hello, Hola` + `{"value":"()"}`）；用例覆盖：无程序 503、预算耗尽 422、满并发 429、挂死的命令 504、`/health` 与 404 不变 |
| **P8.13** ✅ | 批量并发命令 `Fetch`：新 crate `hola_http`（`hyper` + `tokio`，无 TLS）；handler 内部 `JoinSet` 并发、`timeout_ms`、错误按源返回 `{ error }`；HTTPS 明确报不支持 | `crates/hola_http/`、`docs/hola/net-objects.md` | 4 个端到端用例（本地 axum 服务）：两个 120ms 源合计 < 240ms（真的并发）、非 2xx 仍是值、连不上的源不影响其他源、`https://` 报错；`highorder_core` 已装配（`run` 与 `serve`） |
| P8.14 | `Vm` 池化 | `highorder_core` | ⏸ **暂不做**：`vm/new+run-empty` 已是 514ns（0.5µs/请求），相对任何 IO 都可忽略；触发条件是基准显示分配成为瓶颈（十万级并发执行），届时先量再改 |

**P8 完成判据**：`rg thread_local` 为零；`static_assert(Vm: Send, Value: Send,
RuntimeContext: Send + Sync)`；一个请求可以在 `tokio::spawn` 里跑完并支持中途取消；
`hola_vm` 的依赖表里没有 tokio/futures-util。
## 风险与待决策

| # | 风险/决策 | 影响 | 建议 |
|---|---|---|---|
| R1 | `Value` 的 `Send/Sync` | 整个执行能否进 `tokio::spawn` | ✅ **已决策：必须 `Send`**（P8.1–P8.3），不做 `VmSendExecution` |
| R2 | `Object` key 用 `String` 还是 `Hash` | 性能 vs JSON/UI 友好 | `String` + `StaticString` 去重；热点后加 intern |
| R3 | `Unit` 是否 `serde` | 浏览器端预编译字节码（省掉浏览器里的 Hola 前端） | ✅ **JSON 已做**：`.hob` v2 序列化 `CompiledFile`/`Unit`（`Hash`/`Type` 为整数，`StaticString` 建表，派生索引加载后重建），见 [artifact.md](./artifact.md) §5。二进制编码和浏览器端用例仍未做，与 `Value` 语义无关 |
| R4 | 整数 `/` 的 HOLA 语义（int/int → float）与 rune（int/int → int）冲突 | 编译器是否插 `As` | ✅ **已实现**：`/` 就是实数除法，`7 / 2 == 3.5`。VM 保持 rune 的整数 `Div`，编译器把 `/` 降成 `As{float}` + `Div`（`compiler.rs::widen_to_float`）。`%` 仍是整数取余 |
| R5 | `null` 传播由编译器 lowering（`JumpIfNull`×N）还是 VM 特判 | 指令数 vs 纯度 | ✅ **已决策：VM 特判**（`null` 只是普通 `Value`，与值系统无关；编译器不生成 `JumpIfNull`）。已落地：`index_get`、`arithmetic`、`ordering`、`slice` 遇 `null` 出 `null`，`==`/`!=` 按规范照常作答；`?.` 走「先填 `null` 再跳过访问」，与 `.` 同义（区别留给将来的静态检查）。 |
| R6 | 旧 `OpCode` legacy 层保留多久 | 维护成本 | P3 结束删（P0.7 起就只给旧测试用） |
| R7 | `budget` 的实现方式 | 无原子操作环境 | ✅ **已决策：TLS 删除，预算进 `Vm.budget`**（rune 的 `Cell` 方案作废） |
| R8 | 字符串 `len`/切片按字节还是字符 | 长度/索引/切片的含义 | ✅ **已决策并已实现：一律按字符**（`String::len` 数字符，`value[i]` 取第 i 个 `char`）。字节长度作为独立方法，不叫 `len` |
| R9 | `HostCtx` 里 `globals` 用槽位还是 `&Globals` | 槽位需把命令的 `into` 编译成槽位立即数 vs 把 `Globals` 搬进契约层 | 先槽位（契约层保持无执行类型）；命令槽位由编译器给出 |
| R10 | 取消时已经发生的副作用 | 外部语义（原子/幂等/补偿） | VM 只保证“下一个检查点停下”，语义写进对象文档 |
| R11 | `Foreach` 是编译器 lowering 还是宿主解释 | 后者需 `HostCtx` 回调脚本，且引入逐元素重入 | ✅ **按 `IterNext` lowering 进 unit**（偏离 #15）；宿主只提供数据源 |
| R12 | 值遍历去 TLS 的代价 | `Display` 需 `Displayer` 打包器 | ✅ 可接受（只改两个私有函数，公共 API 不变） |
| R13 | 是否做纤维/多任务 VM（一台 `Vm` 内 N 条共享堆的执行流） | 能做，但要拆 `Vm` 状态、共享 `Globals` 与借用守卫相冲、`locals` 变为调度相关 | ❌ **不做**：并发由系统命令的一个 `Future` 提供；扣掉 `spawn`/task/抢占调度（`vm-architecture.md` §7） |
| **R15** | `Function::call` 仍是宿主入口，机器里没有环境能判断「我是不是被 handler 叫起来的」 | 若 handler 拿到函数值并回调，会重新出现无界的原生帧嵌套 | 约定 + 能力收窄：P8.7 的 `HostCtx` **不暴露**「起机器」的能力；我们自己的模块不回调脚本。若将来要放开，就在 `HostCtx` 上带 `depth` 并复检 |
| **R14** | `Value` 如何做到 `Send`（P8.1 的真实成本） | 整个执行能否进 `tokio::spawn`；也决定 P8.2/P8.3 的全部后续改动 | **已做原型验证（stable 1.97），不是「局部替换」。**三条路线：<br>**(b) 安全 Rust（已实现并测过）**：`Shared<T> = Arc<RwLock<T>>`；unsizing 可用；`Ref<'_, T>`/`Mut<'_, T>` 改成持有锁守卫的打包器、在 `Deref` 里 downcast（`MappedRwLockReadGuard` 虽仍 unstable，但不需要它）→ **零 `unsafe`**，且 `Ref`/`Mut` 因此 `!Send`，把「守卫不能跨 await」变成编译期错误。<br>**实测代价**（同一台机器相邻两次 `cargo bench`，基线 = `RefCell`）：<br>`object/read-write` 2.197ms → 2.457ms（**+11.8%**，`std::sync::RwLock` 是 +27%）；<br>`iter/list-100` 24.83µs → 28.38µs（**+14.3%**，`std` 是 +20.6%）；<br>`index` +4.5%、`string` +1.6%、`call` 0%、`arith` −0.7%。<br>即：**借用密集路径 +12~15%，纯算术零成本**，锁选 `parking_lot`（`std` 慢一倍）。<br>**未命中的风险**：`try_read` 在「有写者排队」时可能直接失败（写者优先，平台相关）——已加跨线程用例观察，目前未复现。<br>**(a) rune 式**：`UnsafeCell<T>` + 原子借用状态位 + 手写守卫，性能与今天持平，但需约 200 行 `unsafe` + Miri 审计，与 §6 #21「不用 unsafe」相冲。<br>**(c) 不改**：保持 `!Send`，服务端「VM 线程 + channel」，请求跨线程搬运 |

## 里程碑检查点

- **M0**（P0 完成）：契约冻结，之后不再改 `Inst` 形状（除新增 `Kind`）。
- **M1**（P1 完成）：`hola` 语言能跑函数/递归，编译器与 VM 全部走新路径。
- **M2**（P3 完成）：VM 内无硬编码类型分派，宿主可注册任意对象。
- **M3**（P5 完成）：async/stream/generator/select 在 VM 层可用，语言层接入
  方案已定：`vm-async.md` §3 定稿（A + 默认串行 + 并发由系统命令提供）。
- **M4**（P8 完成）：VM 可进 tokio 任务（`Send`、零 TLS、可取消、预算随执行），
  之后才提语言层的新能力。并发形态已定：**一个命令 = 一个 `Future`**，
  每请求一个 task、各自一台 `Vm`；不做纤维/`spawn`/抢占调度。
