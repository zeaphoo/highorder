# Hola VM 架构（rune runtime 移植版）

> 目标：`hola_vm` 是 rune runtime 的 **std 版移植**，命名、分层、栈语义、halt
> 状态机、错误模型逐条对齐 `workspace/actforce/rune`。差异只允许出现在本文件
> §6「有意偏离」列出的范围内。
>
> 配套文档：[vm-migration.md](./vm-migration.md)（分阶段任务）、
> [vm-async.md](./vm-async.md)（async/stream/generator/select 的接入方式）。

## 0. 运行时模型（tokio + 每任务一次执行）

HOLA 与 rune 的根本差异不在 VM 内部，而在**谁驱动它**：rune 被嵌进别人的 Rust
程序，HOLA 是完整的服务端进程（`highorder` / `highorder --serve`），宿主是
`tokio` 多线程 runtime，**每个请求或后台处理都是一个 async task**。

```text
语言层   无 async 语法；但每个 Call 都是潜在让出点（编译器插 Await）
   │
VM       同步状态机：run() 跑到 Exited / Awaited / Limited / Cancelled
   │
task     一次执行 = [ run() → Awaited → .await → run() → … ] 若干次交替
```

**本章是下面所有决策的依据**

1. **`Vm` 与 `Value` 必须是 `Send`。** `tokio::spawn` 与 axum handler 都要求
   `Future: Send`，而机器状态必须活过 `.await`。这与 rune 的 `!Send` +
   `VmSendExecution` 相反，见 §6 #10。
2. **没有 ambient 状态（TLS 全部移除）。** 一条执行被切成多次 `run()`，任何
   线程级变量都可能在**另一台线程**上被恢复。预算、取消、诊断必须是**执行的
   属性**：`Vm.budget`、`Vm.cancel`、`run(diagnostics)`。见 §6 #24。
3. **`hola_vm` 不依赖 tokio。** 它只实现 `std::future::Future`（`VmResume`）；
   唯一的 async 驱动放在 `highorder_core`，见 §6 #28。
4. **取消 = drop。** tokio 没有取消通知，只有析构。执行必须能在任意 `.await`
   点安全 drop（`Worklist` 已保证），并在指令循环里周期性检查 `Vm.cancel`，
   让长循环主动退出（`VmHalt::Cancelled`，§6 #27）。
5. **顺序语义不变。** 一次 `run()` 内部严格按对象子节点顺序执行，`await` 只
   让出不并发；不允许 driver 用 `join!` 偷偷并发。
6. **并发是系统能力，不是语言能力（也不是 VM 调度能力）。** 一次执行 =
   一个文档的一次求值；`Vm` 只负责把「还没就绪的值」交出去。凡是要并行做的事
   （批量 HTTP、并发查询），都由**一个系统命令内部**完成：它返回**一个**
   `Future`，VM 只等一次。因此语言层没有 `spawn`/fiber/`Race` 原语，指令集里
   也没有 `Select`（P8 删除：没有生产者）；多请求的并发由「每个请求一个 task、
   各自一台 `Vm`」提供（第 1 条）。见 §6 #31 与 [vm-async.md](./vm-async.md) §3。

## 1. crate 分层与依赖方向

```
hola_core          Hash / Protocol / Span / TypeHash        （无依赖）
   ↑
hola_bytecode      数据契约：inst / unit / value / stack / error / handler
   ↑                    ↑                    ↑
hola_compiler      hola_system          hola_vm
   ↑                    ↑                    ↑
                apps/… / crates/highorder（组装）
```

**契约规则（必须遵守）**

| crate | 放什么 | 不许放什么 |
|---|---|---|
| `hola_core` | `Hash`（含 `type_hash([..])`）、`Protocol` 常量表、`Span`/`TypeHash` | 任何执行/分配逻辑 |
| `hola_bytecode` | `Inst`/`Kind`/`InstValue`/`Address`/`Output`、`Unit`+`Logic`、`Value`+`Repr`+`Inline`+`AnyObj`+`Object`+`Vec`+`Shared`、`Stack`、`VmError`、`FunctionHandler`/`RuntimeContext`/`HostCtx`、`Call` | 任何 `ip`/帧/执行循环 |
| `hola_vm` | `Vm`/`CallFrame`/`VmHalt`/`VmExecution`/`VmResume`、`Future`/`Stream`/`Generator`/`Awaited`、`Function`、`ProtocolCaller`、`vm/ops`、`VmDiagnostics` | 数据契约的重复定义；对 tokio 的依赖 |
| `hola_system` | 宿主对象的 `FunctionHandler`/协议实现，注册进 `RuntimeContext` | 对 `hola_vm` 的依赖 |

> 这样 `hola_system` 只依赖 `hola_bytecode`，延续现有
> `docs/hola/io-objects.md` 里“编译器与系统层不依赖 VM”的约束，
> 同时让 handler 拿到 `Stack`/`Output`/`VmError`（rune 里这些都在 runtime 同一
> crate，我们靠契约 crate 达到同样效果）。

## 1.1 文件布局

本节的布局按**实际文件**维护；改动目录结构时同步更新（P8 会删掉 `depth.rs`
与 `budget.rs` 的 TLS，见 §6 #24）。

```
crates/hola_core/src/           lib.rs  hash.rs  protocol.rs  span.rs

crates/hola_bytecode/src/       lib.rs
  inst.rs                       Inst/Kind/InstValue/Address/Output/Range*/Inst*Op + Display
  unit.rs  unit/storage.rs      Unit/Logic/UnitFn/Call/DebugInfo + UnitEncoder/ArrayUnit
  const_value.rs                常量池
  panic.rs                      Panic/PanicReason（panic 是值）
  value/                        mod.rs（Value{Repr}/Inline/Display/try_equal）
                                object.rs string.rs vec.rs tuple.rs range.rs opt.rs iter.rs
  any_obj.rs                    AnyObj + vtable（手写，无宏）
  shared.rs                     Shared<T> + 借阅守卫（Ref/Mut）
  dismantle.rs                  Dismantle/Handover/Worklist
  stack.rs                      Stack{stack,top} + StackError/SliceError/StoreError
  error.rs                      VmError/VmErrorKind（40+ 变体，含 HaltedInfo）
  handler.rs                    FunctionHandler + RuntimeContext
  protocol_impl.rs              内置协议实现（ADD/INDEX_GET/NEXT/DISPLAY_FMT/…）
  depth.rs                      MAX_VALUE_DEPTH（唯一剩下的递归上限）
  host.rs ✚                     HostCtx + HostEvent（P8.7）

crates/hola_vm/src/             lib.rs
  vm.rs  vm/ops.rs              执行循环 / 每个 Kind 的 op_* / 运算派发表
  vm_halt.rs  vm_execution.rs  awaited.rs  isolated.rs
  function.rs  protocol_caller.rs  globals.rs
  future.rs  stream.rs  generator.rs  select.rs
  budget.rs  vm_diagnostics.rs  format.rs（HOLA format spec）
```

✚ = P8 新增。已经删除的：`hola_bytecode::legacy`（旧契约）与运行期的
`opcode.rs`/`module.rs`；`hola_vm/src/{vm_core,opcode,value,host,stack,formatter}.rs`
（拆进 `vm.rs`/`vm/ops.rs`，或移入契约 crate / `inst.rs`）。

## 2. 数据契约（`hola_bytecode`）

### 2.1 `Address` / `Output` / `Inst`（均在 `inst.rs`）

```rust
pub struct Address { offset: usize }   // 帧相对；删除 Address::Const
impl Address { pub const ZERO: Self; pub const INVALID: Self; fn output(self) -> Output }

pub struct Output { offset: usize }    // usize::MAX == discard
impl Output { fn keep(addr: Address) -> Self; fn discard() -> Self; fn as_addr(self) -> Option<Address> }

pub struct Inst { kind: Kind }         // 必须 Copy
pub enum InstValue { Unit, Bool(bool), Char(char), Signed(i64), Unsigned(u64), Float(f64), Type(Type), Hash(Hash) }
```

**硬性要求**

- `Inst: Copy`：`ArrayUnit` 直接 `*inst` 取出（rune `unit/storage.rs:139`）。
  因此 `Kind` 的字段只能是 `usize`/`Address`/`Output`/`Hash`/`InstValue`/枚举，
  **不许出现 `String`/`Vec`**。
- 跳转一律**相对偏移**，经 `Unit::translate(jump)` 换算成 ip
  （为函数切段与模块链接留路）。
- 字面量走 `Store{InstValue}`；复杂常量（对象/嵌套数组）走 `Constant{hash}`。

### 2.2 `Value`

```rust
pub struct Value { repr: Repr }
pub enum Repr {
    Inline(Inline),
    Any(AnyObj),        // Rc/Arc 共享 + vtable，承载 String / Vec / Object / Function / Future / …
}
pub enum Inline {
    Empty, Unit, Null,  // Null 为 HOLA 新增，见 §6
    Bool(bool), Char(char), Signed(i64), Unsigned(u64), Float(f64), Type(Type), Hash(Hash),
}
```

- 不实现 rune 的 `Repr::Dynamic`/`AnySequence`（那是 struct/tuple-struct 用的，
  HOLA 没有）。
- `String`/`Vec`/`Object` 统一用 `Shared<T>` + `Ref`/`Mut` 守卫
  （形状照 `shared.rs`/`ref.rs`/`borrow_ref.rs`/`borrow_mut.rs`），越权访问报
  `AccessError`而不是 UB。**必须用 `Arc` + 原子借用状态位，不能用 `Rc<RefCell>`**：
  `Value` 必须是 `Send`（§0），否则拿不到 `tokio::spawn` 的门票。

  > ✅ **已经按路线 (b) 落地并测过**（P8.0，零 `unsafe`）：`Shared<T> = Arc<RwLock<T>>`
  > （`parking_lot`），`Ref<'_, T>`/`Mut<'_, T>` 是持有锁守卫的投影打包器，
  > `Deref` 里 downcast。于是 `Ref`/`Mut` 变成 `!Send` —— 正好把「守卫不能跨
  > `await`」变成编译期错误。代价实测：借用密集路径（对象读写、迭代）+12~15%，
  > 纯算术不变；`std::sync::RwLock` 要多一倍。数据与另两条路线见
  > `vm-migration.md` **R14**。`AnyObj` 的 `dyn Any` 尚未加 `Send + Sync` 界，
  > 这是 P8.1/P8.2 的下一步。
- `AnyObj` 手写 vtable（不用宏）：
  `type_hash` / `borrow_ref` / `borrow_mut` / `dismantle` / `drop` / `is_owned`。
- `Dismantle`/`Handover`/`Worklist` 先定义接口；P5（async）前必须真正实现，
  否则未 await 的 `Future`/`Generator` 链在 drop 时逐层递归爆栈。

### 2.3 `Unit`（原 `Module`）

```rust
pub struct Unit { logic: Logic, debug: Option<Box<DebugInfo>> }

pub struct Logic {
    storage: ArrayUnit,                              // Vec<Inst>
    functions: HashMap<Hash, UnitFn>,                // 函数表
    entries: HashMap<Hash, Hash>,                    // HOLA：Program.name → 函数 hash
    static_strings: Vec<Arc<StaticString>>,          // 字符串字面量去重
    static_string_index: HashMap<Arc<str>, usize>,   // ↑ 的去重索引
    static_object_keys: Vec<Arc<[String]>>,          // 对象字面量/模式匹配 key 集
    static_object_keys_index: HashMap<Vec<String>, usize>,  // ↑ 的去重索引
    drop_sets: Vec<Arc<[Address]>>,                  // 作用域退出回收
    constants: HashMap<Hash, ConstValue>,            // 复杂常量
    globals: Vec<Option<ConstValue>>,                // 静态槽 + 初始值
    globals_rev: HashMap<Hash, usize>,               // 静态项 TypeHash → 槽
}

pub enum UnitFn { Offset { offset: usize, call: Call, args: usize, captures: Option<usize> } }
pub enum Call { Immediate, Async, Stream, Generator }
```

- `Vm` 持 `Arc<Unit>`，**不再复制 constants**（现状 `vm_core.rs:69`）。
- `entries` 与 `spans`（`DebugInfo`）是 HOLA 唯一新增的表：多 `Program` 入口，
  以及错误能定位回对象树路径（`Program.xxx.yyy`）。
- `pub type Module = Unit;` 保留别名，编译期/示例不中断。

### 2.4 `Stack`

```rust
pub struct Stack { stack: Vec<Value>, top: usize }  // top = 当前帧基址
```

必须提供（与 rune `memory.rs` 同名同义）：`at`/`at_mut`/`slice_at`/
`slice_at_mut`/`store`/`swap_top`/`pop_stack_top`/`drain`/`resize`/`addr`。
错误：`StackError`/`SliceError`/`StoreError`。

**契约**：`store` 覆盖旧值时把旧值交给 `Worklist`（而不是就地 `=`），
越界一律报错（**不再自动 push `Null` 扩容**，见 `vm_core.rs:98`）。

### 2.5 错误与宿主

```rust
pub struct VmError { kind: Box<VmErrorKind> }   // 内部携带 ip/span/location

/// handler 能做的事：能力，不是机器内部状态。全部 `&self`——globals 是共享的、
/// 预算是原子计数、取消是原子标志，所以 handler 不需要独占机器（也给不了）。
pub trait HostCtx {
    fn global_get(&self, slot: usize) -> Option<Value>;
    fn global_set(&self, slot: usize, value: Value) -> bool;
    /// 从执行预算里扣；返回 false 表示耗尽。原生循环走这里。
    fn consume(&self, units: usize) -> bool;
    fn is_cancelled(&self) -> bool;
    /// 造一个机器会等待的值（runtime 拥有 Future 值类型，宿主造不出来）。
    fn future(&self, future: HostFuture) -> Option<Value>;
    /// 把阻塞工作丢给执行器，返回一个机器会等待的值。
    fn blocking(&self, work: BlockingWork) -> Option<Value>;
}

/// 没有机器时（`Function::call` 这种宿主入口）用的空实现。
pub struct DetachedHost;

pub type Call =
    fn(&mut Stack, Address, usize, Output, &mut dyn HostCtx) -> Result<(), VmError>;

/// 状态化 handler（P8.2 已落地）：状态是 `Shared<S>`，闭包是
/// `Arc<dyn Fn(..) + Send + Sync>`，所以 `RuntimeContext: Send + Sync`。
fn with_state<S: Send + Sync + 'static>(state: Shared<S>, f: impl Fn(&mut S, ..) + Send + Sync);

pub struct RuntimeContext { functions: HashMap<Hash, FunctionHandler>, deprecations: … }
```

- **不再有 env TLS**：rune 的 `EnvProtocolCaller` 存在是因为嵌入者要在 VM 之外
  调 `Value::display_fmt`；HOLA 的内置协议实现在 `protocol_impl::call_builtin`
  里，不需要任何 context，`NoVm` 就够（§6 #29）。
- **能力审计走 `VmDiagnostics`**，不走 handler：`op_call` 手里就有 hash，比让每个
  handler 自己上报更可靠。
- 宿主注册时只能捕获**进程级、可共享**的依赖（连接池、配置）；**请求级**的追踪、
  取消、租户、预算必须从 `HostCtx` 拿。跨 task 共享的 `Rc<RefCell<_>>` 是错
  误设计（§6 #11）。
- 参数仍以「栈地址 + count + out」传递；只有确实需要预算/取消/globals 或
  想审计时，handler 才碰 `HostCtx`。
- `globals` 按**槽位**暴露而不是 `&Globals`：这样 `HostCtx` 留在契约 crate
  而不必把 `Globals` 搬进 `hola_bytecode`（若将来搬，可直接换成 `&Globals`）。

## 3. 执行器（`hola_vm`）

```rust
pub struct Vm {
    context: Arc<RuntimeContext>, unit: Arc<Unit>, ip: usize, last_ip_len: u8,
    stack: Stack, call_frames: Vec<CallFrame>, globals: Globals, worklist: Worklist,
    budget: Budget, cancel: CancelFlag,
}
pub struct CallFrame { ip: usize, top: usize, isolated: Isolated, out: Option<Output> }
```

方法面：`new`/`with_stack`/`with_globals`/`with_budget`/`budget`/`budget_mut`/
`without_runtime`/`is_same*`/`execute(name, args)`/`call`/`complete`/
`async_complete`/`into_execution`/`run(&mut dyn VmDiagnostics) -> VmHalt`/
`push_call_frame`/`pop_call_frame`/`pop_call_frame_from_call`/`splice_call`/
`store`/`dismantle_to`/`dismantle_clear`/`cancel`/
`lookup_function_by_hash`/`call_instance_fn`/`try_call_protocol_fn`。

与 rune 的差异只有三处，且都是 §0 的直接后果：多了 `with_budget`/`cancel`
（预算是执行的属性）；没有 `with`/`with_mut`（没有 env TLS）；没有 `VmCall`
跨 context 机制（一次运行一个 unit）。

```rust
pub(crate) enum VmHalt {
    Exited(Option<Address>), Limited, Cancelled,
    Yielded(Option<Address>, Output), Awaited(Awaited),
}
```

`Limited` 与 `Cancelled` 是两个 halt（配额用完 / 客户端走了），不要合并：
前者要告警，后者是正常路径；两者都让帧正常回卷。

**执行循环契约**

1. 每指令先从 `Vm.budget` 扣一个许可，耗尽返回 `VmHalt::Limited`；`Vm.cancel`
   置位时返回 `VmHalt::Cancelled`。
2. `unit.instruction_at(ip)` 取 `(Inst, len)`，`last_ip_len = len`，`ip += len`。
3. 指令以 `&Inst` 执行（**不许 `clone()`**，现状 `vm_core.rs:1359`）。
4. 帧返回走 `op_return_internal`：结果写回 `CallFrame.out`，`ip` 恢复为
   `CallFrame.ip`，只有**没有帧**时才是 `Exited`。
5. 掉出指令区 → `VmErrorKind::IpOutOfBounds`（现状静默 `break`）。

## 4. 指令集（`Kind`）

保留 rune 的形状，删除 HOLA 语言层不存在的部分。共 54 条（P8 删掉了 `Select`）：

```
Allocate Store Constant Copy Move Drop Swap
Return ReturnUnit
Jump JumpIf JumpIfNot JumpIfNull*
Call CallOffset CallFn LoadFn CallAssociated LoadInstanceFn
Closure Environment
Vec VecPush Tuple1 Tuple2 Tuple3 Tuple4 Tuple
Object ObjectIndexGetAt ObjectIndexSet IndexGet IndexSet TupleIndexGetAt TupleIndexSet
RangeFrom RangeFull RangeInclusive RangeToInclusive RangeTo Range
GlobalGet GlobalSet
String StringConcat Format
Arithmetic Bitwise Shift AssignArithmetic AssignBitwise AssignShift
Op Not Neg
Try Panic MatchType MatchSequence MatchObject
IterNew IterNext
PushHandler PopHandler Raise
BeginTransaction CommitTransaction RollbackTransaction
Await Yield YieldUnit
```

`*` = HOLA 新增（null 传播 / `??` / `?.`），见 §6。

### 4.1 旧 `OpCode` → 新 `Kind` 映射（95 → 67）

| 旧 | 新 | 备注 |
|---|---|---|
| `Add Sub Mul Div Mod` | `Arithmetic{op}` | `checked_*`，溢出 → `Overflow/Underflow` |
| `Eq Ne Lt Le Gt Ge` | `Op{op: Eq/Neq/Lt/Le/Gt/Ge}` | 走协议，支持字符串/列表/对象 |
| —（HOLA 新增） | `Op{op: In}` | `in`：列表/元组成员、对象 key、子串 |
| —（HOLA 新增） | `Arithmetic{op: Pow}` | `**`：整数幂；负指数/float 走 `powf` |
| `And Or` | `Op{And/Or}` | 只在**已求值**的 bool 上用；短路由编译器发 `JumpIfNot` |
| `Not` | `Not` | |
| `BitwiseAnd Or Xor` | `Bitwise{op}` | |
| `BitwiseNot` | `Bitwise{op: BitNot}` | HOLA 新增（`~` 整数），记入偏离表 |
| `ShiftLeft ShiftRight` | `Shift{Shl/Shr}` | |
| `ObjectCreate` | `Object{slot: 空 key 集}` | |
| `ObjectSet` / `ObjectGet` | `ObjectIndexSet{slot}` / `ObjectIndexGetAt{slot}` | 静态 key；动态 key 走 `IndexSet/IndexGet` |
| `FloatPow` `FloatSqrt` | 删除 | 变成宿主函数（`math.pow` 等） |
| `Clone` | 删除 | `Value` clone = `Arc` 增计数 |
| `Typeof` | 删除 | 宿主函数 `type_of`，与 rune `std::any::type_of` 一致 |
| `LoadConst` | `Store{InstValue}` / `Constant{hash}` | |
| `Move` `Copy` `Drop` `Swap` | 同名 | |
| `Jump` | `Jump{offset}` | 相对偏移 |
| `JumpIfTrue` / `JumpIfFalse` | `JumpIf` / `JumpIfNot` | |
| `LoadFn` | `LoadFn{hash}` | 需函数表 + `RuntimeContext` |
| `Call` | `Call{hash,addr,args,out}` | |
| `CallFn` | `CallFn{addr,args,out}` | 调函数值 |
| `CallHost` | `Call{hash,…}` | 宿主函数与字节码函数共用一条指令 |
| `CallOffset` | `CallOffset{offset,call,addr,args,out}` | |
| `CallAssociated` / `LoadInstanceFn` | 同名 | 协议方法派发 |
| `Return` | `Return{addr}` / `ReturnUnit` | |
| `MakeArray` | `Vec{addr,count}` |
| —（HOLA 新增） | `VecPush{target,value}` | `Query` 过滤结果与动态列表追加 | |
| `IndexGet` / `IndexSet` | 同名 | 协议 `INDEX_GET`/`INDEX_SET` |
| `Tuple` `Tuple1` `Tuple2` `Tuple3` | `Tuple` `Tuple1..4` | |
| `TupleIndexGetAt` / `TupleIndexSet` | 同名 | |
| `Range` | `Range*` 六条 | |
| `StrConcat` | `StringConcat` | |
| `StrLen StrIndexGet StrSlice StrFind StrReplace` | **删除** | 字符串实例方法（协议），rune 无这些指令 |
| `TypeCheck` / `MatchTest` | `MatchType` | |
| `DestructTuple` | 删除 | 编译期展开成 `Environment`+`TupleIndexGetAt` |
| `Match` | 删除 | 编译期展开成 `MatchType/MatchSequence/MatchObject` + `Jump` |
| `PushFrame PopFrame SetLocal GetLocal` | **删除** | 由 `CallFrame` + 帧相对 `Copy/Move` 取代 |
| `SetGlobal` / `GetGlobal` | `GlobalSet{slot}` / `GlobalGet{slot}` | 槽位而非 `HashMap<String,_>` |
| `FuncCall` / `FuncReturn` | `CallOffset` / `Return` | |
| `Throw` | `Panic{reason}` | panic 值 + handler 回卷 |
| `TryCatch` | `Try{addr,out}` | |
| `GuardException CatchException ClearException` | **删除** | 由 `Panic` 值 + `Try` 覆盖 |
| `Neg` | `Neg` | |
| `As` / `Is` / `IsNot` | `Op{As/Is/IsNot}` | |
| `Try` | `Try` | 协议 `TRY`（`ControlFlow`） |
| `Struct` | **删除** | HOLA 无结构体，实例用 `Object` |
| `IterNew` | `IterNew{source,out}` | 集合（list/tuple/range）→ `Iter`；`Each` 的生产者 |
| `IterNext` | `IterNext{addr,jump,out}` | 接受 `Iter`；旧的 `Opt` 形式仍保留 |
| —（HOLA 新增） | `PushHandler{label,out}` / `PopHandler` / `Raise{addr}` | `on_error` 的受保护区域与 `rethrow` |
| —（HOLA 新增） | `BeginTransaction` / `CommitTransaction` / `RollbackTransaction` | `Memory` 全局槽快照与回滚 |
| `Closure` / `Environment` | 同名 | 捕获集真的存进 `Value::Function` |
| `Format` | `Format{format,args,out}` | `format` = `static_strings` 槽位 |
| `Await` `Yield` `YieldUnit` | 同名 | 见 `vm-async.md` |
| `Allocate` | `Allocate{count}` | |
| `Pop` | 删除 | 用 `dismantle_to` / 批量 `Drop` |
| `Nop` | 删除 | |
| `Halt` | 删除 | 帧跑完即 `Exited` |

## 5. 语义契约（实现时必须逐条对上）

| 项 | 契约 |
|---|---|
| 栈寻址 | `Address` 相对当前帧 `top`；跨帧不可见；越界报错 |
| 值传递 | `Copy`/`Move` 只搬 `Value`（16 字节 + Arc 计数），不深拷贝 |
| 数值 | 整数 `checked_*`；`Div`/`Rem` 区分 `DivideByZero` 与 `Overflow`（`i64::MIN / -1`） |
| 布尔跳转 | `JumpIf` 只认 `Inline::Bool(true)`（rune 语义）；非 bool 走 `Protocol::TRUTHY` 兜底（HOLA 偏离） |
| 索引 | 快速路径（tuple/object/vec/string）+ `Protocol::INDEX_GET` 兜底，不支持才报 `UnsupportedIndexGet` |
| 错误 | 每帧回卷（`pop_call_frame` + `dismantle_to`）；`VmError` 带 ip/span；不静默吞 |
| panic | `Panic` 是**值**；`Try` 在最近的 handler 着陆；未捕获则由 `VmErrorKind::Panic` 冒泡 |
| globals | `Globals` = `Arc<Shared<[Value]>>`，可在 VM 运行期间由宿主读写（rune 同款） |
| 预算 | `Vm.budget` 字段，每条指令扣一次；`Limited` 是正常 halt 而不是错误；宿主模块经 `HostCtx::consume` 从**同一份**预算里扣 |
| 取消 | 指令循环与原生循环检查 `Vm.cancel`；`Cancelled` 与 `Limited` 是两个 halt（客户端走了 / 配额用完） |
| 诊断 | `VmDiagnostics::function_used(context, hash, at)`，仅在标记弃用时回调；`HostCtx::event` 供能力审计 |
| 隔离 | `Isolated` 只区分「宿主入口帧」；一次运行一个 unit，跨 unit 调用报 `ForeignFunction` 而不是切 context |
| 线程 | `Vm`/`Value`/`VmExecution`/`App`: `Send`（`Value`/`RuntimeContext`/`Globals` 还要求 `Sync`）；一次 `run()` 内部同步，`.await` 只发生在 `run()` 之间；工作区里没有任何 `thread_local!` |
| 并发 | **语言不可见**：一个命令返回一个 `Future`，批量并发在该命令的宿主实现里（它内部就是 `join`）；一次执行内可挂多个 future，但那是宿主能力，不是语法 |
| 值相等 | 容器按内容递归比较；数值跨表示（`1 == 1.0`）由机器在协商标量前处理；浮点遵循 IEEE 754（`NaN != NaN`、`-0.0 == 0.0`） |
| 值遍历上限 | 比较/格式化下行最多 64 层容器，深度显式传递：第一个 64 层可比，第 65 层报 `MaxValueDepth`；格式化不可失败，读作 `…` |

### 5.1 值语义与资源上限

`Value` 的递归只有三处：相等（`try_equal`）、格式化（`Display`）、`dismantle`
（后者用 worklist，不递归）。前两处都带一个**显式深度**，因为值图是运行期
构造的，深度与源码无关：

```text
[[[[…]]]]           ← 三行 HOLA 就能造出一万层
```

栈溢出在 Rust 里是 abort，不是 `VmError`，所以上限必须先于递归检查。

```rust
// 格式化：std 的 Display 签名容不下额外参数，用一个打包器带着深度下行
Value::fmt(&self, f)          → Displayer { value: self, depth: 0 }.fmt(f)
// 比较：内部带深度的版本，公共 API 从 0 开始
try_equal_at(&self, other, depth: usize)
```

**不再用线程本地存计数。** 计数器之所以在 rune 里必须 ambient，是因为比较会穿到
宿主实现的协议函数（新的 native 帧）而局部变量在那条边界上会归零。HOLA 不
需要这个：协议实现要么是内置纯函数（无需跨边界），要么经 `HostCtx` 拿到上下文；
所以深度可以直接当参数传。

**执行嵌套上限整个删除。** 它原本为了给「宿主 native 帧回调脚本」封顶；但那
条曾经的“跨单元慢路径”在单 unit 设计里是 bug，改成报 `ForeignFunction` 后嵌套
永远只有「driver → run」一层。

## 6. 有意偏离 rune（唯一允许的差异清单）

| # | 项 | rune | hola | 理由 |
|---|---|---|---|---|
| 1 | 分配 | `rune-alloc`，fallible `try_*`，`no_std` | `std` + `Vec/Box/Arc`，保留 `Result<_, VmError>` 外形 | 宿主是 apps/wasm，不值得为 no_std 付代价 |
| 2 | 宏 | `#[rune::function]`、`#[derive(Any)]` | 手写 `FunctionHandler::new` + `AnyObjVtable` | 明确不要宏 |
| 3 | 结构体/枚举 | `Repr::Dynamic`、`AnySequence`、`Struct/EmptyStruct/TupleStruct`、`ConstConstruct` | 不做 | 语言层无 struct/enum |
| 4 | 指令存储 | `ArrayUnit` 或 byte-code | 仅 `ArrayUnit` | 可读性/调试优先 |
| 5 | import | `Item`/`ItemBuf` | `Hash::type_hash(["ConsoleOut"])` | 无模块系统 |
| 6 | `null` | 无（`Inline::Empty` 语义为“不可实例化”） | 新增 `Inline::Null` + `JumpIfNull` + `Protocol::TRUTHY` | HOLA 规范要求 null 与真值 |
| 7 | 整数取反 | 无 | `Bitwise{op: BitNot}` | HOLA `~` |
| 8 | 字符串方法 | 实例函数（`str.len()` 等） | 同（删除 `Str*` 指令） | 与 rune 一致 |
| 9 | 编译期 | HIR/meta/`compile`/`query` | `hola_compiler` 直出 `Unit` | 现有分层已对 |
| 10 | `Send/Sync` | `!Send` VM + `VmSendExecution` | **必须 `Send`**：`Shared` 用 `Arc` + 原子借用状态，`Stack`/`Value`/`VmExecution` 断言 `Send` | 宿主是 tokio 多线程 runtime，每请求一个 task（§0） |
| 11 | 状态化宿主 | 宏生成的无状态 handler | `HostCtx` 参数（能力）+ 注册时只捕获进程级依赖 | 无宏；且 `Rc<RefCell<_>>` 在多任务下是共享可变状态，语义错误 |
| 12 | 诊断位置 | 每条指令的 span（AST 携带位置） | 对象树路径 `Program.x.y` + 可选 span | HOLA AST 不携带位置 |
| 13 | `Try` 的覆盖范围 | `Result`/`Option` + `Protocol::TRY` | panic 值重抛 + `TRY` 协议回落（`Result`/`Option` 仍未落地） | 语言暂无 `Result`/`Option` |
| 14 | 协议实现的来源 | 原生函数 + 字节码 `impl` 块 | 原生函数 + `protocol_impl` 内置实现 | 语言暂无用户自定义类型 |
| 15 | 迭代的触发点 | 编译器从 `for` 循环 lowering | 编译器从对象（`Foreach` 等）lowering；`IterNext` 读 `Opt` | HOLA 的集合遍历是命令对象 |
| 16 | 协议查找顺序 | 上下文 → 单元 → 内置 | 上下文 → 单元 → 内置（同 rune） | — |
| 17 | 闭包的捕获传递 | `OwnedTuple` 作为隐藏的额外实参 | 同（`Vec<Value>` 收成元组，压在声明参数之后） | 与 rune 一致，只是不用 `try_*` |
| 18 | 闭包的跨机调用 | 返回 `VmCall` halt 交给执行器 splice | 直接建嵌套机器同步跑完（P8 后改为报 `ForeignFunction`） | 先正确；P8 把它转成错误，见 #30 |
| 19 | async 调用的落地方式 | `VmCall` halt → 执行器建 future / 切 context | `call_offset_fn` 直接建未启动机器并包成 `Future`；`await` 时 `splice_call` | 单 unit 单 context，没有可切换的东西 |
| 21 | `Future` 的表示 | 裸指针 + vtable | `Box<dyn Future>` / `Box<VmFuture>` | 不用 unsafe |
| 22 | `**` 的落地 | 编译成原生函数调用 | `InstArithmeticOp::Pow`（整数幂 / 负指数转 float） | 表达式规范要求 `**`，不值得为它引一个宿主函数 |
| 23 | `in` 的落地 | 无（用迭代器/`contains`） | `InstOp::In`（列表/元组/对象 key/子串，`null` → false） | 表达式规范要求 `in` |
| 24 | 环境状态 | `Env` TLS（context/unit/globals/诊断/深度计数） | **零 TLS**：预算进 `Vm.budget`，取消进 `Vm.cancel`，值深度显式传，执行嵌套计数删除 | 每任务一次 async 执行，线程级状态会在错误的线程上被恢复 |
| 25 | 值遍历上限的实现 | `env.rs` 线程本地计数（`MAX_VALUE_DEPTH`=64） | 显式深度：`Displayer{value, depth}` + `try_equal_at(depth)` | 打包器绕开 `Display` 的签名限制；契约 crate 里不留全局状态 |
| 26 | 超限时的格式化 | 报错向上冒泡 | `Display` 读到 `…`，`try_equal` 报错 | 格式化不能返回 `VmError`；比较可以，所以只有比较报错 |
| 27 | 取消 | 无（靠 drop） | `VmHalt::Cancelled` + `Vm.cancel` 检查点（与预算同一处） | 服务端需要中断，且要区分“客户端走了”与“配额用完” |
| 28 | async 驱动 | 嵌入者自己驱动 | `highorder_core::execute` 一处 driver；`hola_vm` 零 tokio 依赖 | 保持 VM 可单测，且依赖方向不倒置 |
| 29 | 协议派发所需环境 | `EnvProtocolCaller` + `MissingInterfaceEnvironment` | 无；内置实现在 `protocol_impl`，`NoVm` 足够 | HOLA 的 VM 语义不依赖宿主注册，因而 `Value` API 在 VM 外也能用 |
| 30 | 执行嵌套 | `MAX_EXECUTION_DEPTH`（32）+ `enter_execution` | 删除；跨 unit 调用报 `ForeignFunction`，handler 不给「起机器」的能力 | 单 unit 下嵌套恒为一层；上限只掩盖 bug |
| 31 | 并发模型 | `await`/`select` 是语言语义；`VmCall` + 多 context 切换 | 一次执行只等**一个**值；并发一律由系统命令的一个 `Future` 内部完成；**没有** `Inst::Select`、`spawn`、fiber、抢占调度 | 高层声明式语言：并发属于 IO 能力。`Select` 也没有生产者——编译器给每条命令都插 `Await`，而「赛跑 N 个请求」在一个命令的 future 里做更好（能取消输家、能限流、能返回更多信息） |

## 7. 明确不做

async 语法、宏系统、结构体/枚举、模式匹配的字节码级支持（编译期展开）、
`no_std`、HIR/meta、语言服务器、REPL、字节码二进制编码（先只做
`ArrayUnit`；`.hob` v2 已有 JSON 序列化，见 [artifact.md](./artifact.md)）。

另外三项**明确不做**（§0 第 6 条、§6 #31）：

- **语言层并发原语**（`spawn`/`task`/`Race` 语法）：并发是系统命令的内部实现；
- **纤维/多栈 Vm**（一台 `Vm` 内有 N 条共享堆的执行流）：`Globals` 共享会与
  借用守卫、声明式可预测性相冲，收益只在十万级并发时才显现；
- **抢占式切片调度**（`VmHalt::Preempted` + ready-queue）：并发由 tokio 提供，
  VM 侧只需预算与取消两个检查点。
