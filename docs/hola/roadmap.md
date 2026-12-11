# 实现路线：从规范到可执行语义

这份文档回答一个问题：**规范已经写完了，接下来按什么顺序把它变成代码与用例？**

它不重复定义。每个阶段的语义仍然以对应文档为准；这里只定顺序、验收标准，以及
"这一阶段要新增哪些可执行材料"。对象当前状态以 [`spec-status.md`](./spec-status.md)
和 `crates/hola_bytecode/src/registry.rs` 为准。

> 状态：P0–P7 已完成；P8 的一致性、加固、HTTP/Store 安全、UI 交互、语言剩余口子
> 已按路线落地。剩余是可选优化（二进制 `.hob`、nightly 长跑、Windows 运行时 CI）。
> 当前状态以 [spec-status.md](./spec-status.md) 与
> `crates/hola_bytecode/src/registry.rs` 为准。

## 1. 原则

1. **先有判据，再写实现**：每一层落地前，先有能失败的语料（syntax / semantics /
   compile error / runtime error）。没有用例的 ✅ 不算完成。
2. **一次只开一个语义边界**：流控、失败、值层、数据、页面各自独立验收；不把
   "顺便把 Query 也做了"塞进一个 PR。
3. **文档、注册表、用例三方一致**：一个对象在 `registry.rs` 里有一行，在文档里有
   一节，在语料里至少有一条（或显式标注"仅客户端"）。
4. **确定性**：时间、随机、会话、存储全部由夹具注入；语料不依赖真实时钟与网络。

## 2. 现状

已实现（✅）：

- 语法、表达式、7 种值、`Program.locals` / `into:`；
- 值层：字符串、集合、数字显示（`values.md` §2、§3、§5，62 条表驱动用例）；
- `bigint` / `decimal`：字面量、精确提升、34 位 half-even 除法、JSON 精确解析；
- `Program`、`ConsoleOut`、`ConsoleInput`、`Fetch`；
- VM 59 条指令、异步、预算、取消、Miri、属性测试；
- 编辑器 wasm、渲染树协议、React 客户端、最小 HTTP 服务。

已落地：流控、失败、高阶函数、正则、日期/时间、数据模型（Memory/Session/Store）、
查询/聚合、事务与幂等键、迁移、`Page` 服务端、`Serve`/`Service`/WS、多文件编译、
UI 名称与交互映射、HTTP 限额/同源/路径安全、真实身份头与登录重签、SQLite Store、
JSON 会话后端。

剩余 ❓/可选：`lookup` 的跨表 join（当前是列表内查找）、`Fn.now`/`Fn.today`（不注入
时钟）、二进制 `.hob`、Windows 运行时 CI、nightly fuzz/bench 长跑。

## 3. 路线

```text
P0 基建 ✅ ──▶ P3a 值层纯函数 ✅ ──▶ P3b bigint/decimal ✅ ──▶ P3c 正则 ✅
                                                              │
                                                              ▼
                                                      P1 流控/复用 ✅
                                                              │
                                                              ▼
                                                      P2 失败处理 ✅
                                                              │
                                                              ▼
                                              P3.5 多文件 ✅ ──▶ P4 数据模型/查询/事务（进行中）
                                                              │
                                                              ▼
                                                   P5 Store/Session/迁移
                                                              │
                                                              ▼
                                                   P6 Page/服务/UI
                                                              │
                                                              ▼
                                                   P7 工具链/编辑器
                                                              │
                                                              ▼
                                                   P8 一致性与加固
```

**为什么 P3a/P3b 先于 P1**：值层纯函数不依赖流控；`bigint`/`decimal` 会改数字字面量、
显示、比较与 JSON 解析，越晚做，P1/P4 的数值期望越要重写。高阶函数（P3d）依赖
`Function`，所以留在 P1 之后。

### P0 基建（✅ 已完成）

**目标**：让后面每一层都能"写一条用例就验一条语义"，并且失败能指出位置。

已完成：

- `hola_bytecode::registry`：所有文档对象一张表（类别、状态、规范位置）；
  编译器对"已定义未实现"给专门诊断，`highorder_core::functions` 断言安装集与表一致。
- 三个可执行语料目录：`semantics/`、`compile_errors/`、`runtime_errors/`；
  统一 `// spec:` / `// tags:` 头部；`scripts/spec-coverage.sh` 检查缺失标签并汇总。
- 编译器为每条指令写入 span 与 source id；`Unit` 保存文件表与行首偏移；
  `VmError` 能给出 `file:line:column`。
- `run`/`serve` 编译时带上真实文件名，运行期错误不再只有字节范围。

退出标准（已满足）：`cargo test --workspace` 全绿，`scripts/spec-coverage.sh` 无缺失标签。

P0 留到需要时再补的两件（不阻塞 P1）：

- `setup:` 夹具（固定时钟、种子随机、`user`、`session`、`store`）：流控与失败阶段还
  用不到，P4 前随第一个数据用例一起加；
- 表格生成器（TOML → `.hola`）：P3 的函数/数值笛卡尔积才值得生成，P0 先保持手写
  用例可 review。

### P3 值层与数值（先做）

#### P3a 字符串、集合、数字显示（✅ 已完成）

**范围**：`values.md` §2 的 10 个字符串函数、§3 的 10 个集合函数、§5 的
`format_number`。

已落地：

- `trim` / `upper` / `lower` / `split` / `replace` / `starts_with` / `ends_with` /
  `index_of` / `pad_start` / `pad_end`；
- `sort`（稳定、`-field`、`null` 最先）/ `unique` / `reverse` / `flatten` /
  `sum` / `avg` / `min` / `max` / `take` / `skip`；
- `format_number`（固定小数位、half-even）；
- 首参 `null` 传播；字符串一律按字符；集合返回新列表，不改原值。

语料：`crates/highorder_core/tests/values.rs`，62 条表驱动用例，覆盖正常值、
空集合、`null`、Unicode、类型错误与边界。注册表与安装集已同步。

#### P3b `bigint` / `decimal`（✅ 已完成）

**范围**：数字字面量、`Value` 表示、算术、比较、显示、序列化、`Fetch` JSON 数字。
`data_type: Decimal { scale }` 属于数据模型，随 P4 的 `Property` 校验一起接。

**验收**：

- 超出 `i64` 的整数字面量自动成为 `bigint`；`int` 溢出仍报错。
- `12.50` 是 `decimal`，scale 来自字面量；`0.1 + 0.2 == 0.3`；`str(3.0) == "3.0"`。
- 除法除不尽按 34 位有效数字 half-even；除零仍报错。
- `float` 与 `decimal` 混算报错；`int → float` 必须显式 `as`。
- JSON 里带小数点/指数的数字按文本解析成 `decimal`，整数按 `int`/`bigint`。

已落地：`ConstValue::BigInt`/`Decimal`、`Value` 的堆上表示、精确提升算术、34 位
half-even 除法、JSON 数字按文本解析；`numbers.hola` / `display.hola` 已更新，
`crates/highorder_core/tests/numerics.rs` 有 50+ 条表驱动用例。显式
`divide(a,b,precision,mode)` 还没提供，留到需要它的数据/报表阶段。

#### P3c 正则（✅ 已完成）

**范围**：`matches`、`Property.pattern`、`Validate.pattern`；只允许线性时间语法。

已落地：`hola_bytecode::regex`（`regex` crate，线性时间）、字面量编译期校验、
`matches()` 搜索语义、1 MiB 输入 / 4 KiB pattern 上限、64 条 LRU 缓存、稳定错误码
`pattern_syntax` / `pattern_too_long` / `input_too_long`。语料在
`highorder_core/tests/regexes.rs` 与 `compile_errors/regex_*.hola`。

`Property.pattern` / `Validate.pattern` 的字段级校验要等 P4 的 `Shape`/`Validate`
落地；引擎与编译期校验已经就位。

#### P3d 高阶函数（✅ 已完成）

`map` / `filter` / `reduce` / `any` / `all` 的第二个参数是静态 `Function` 名字，
编译期降成"迭代 + `Call`"；传入 `{ item, index }`（`reduce` 另有 `acc`），
空集合 `any=false` / `all=true`。语料在
`highorder_core/tests/semantics/values_high_order.hola`。

### P1 流控与复用（✅ 已完成）

**范围**：`when`、`Branch`、`Each`、`Match`/`CaseValue`、`Foreach`、
`Function`/`InvokeFunction`、`Routine`/`InvokeRoutine`、`Action`/`InvokeAction`；
`it` / `it_index` 根变量。

**要改**：`hola_compiler`（命令内联、`JumpIf*`/`IterNext`、`UnitFn::Offset`）、
`hola_vm`（迭代器、函数帧）、`highorder_core`（Action 执行入口）。

**验收**：

- `when` 假 → 命令不执行、`into` 绑 `null`；条件求值错误 → 整个失败。
- `Branch` 条件只求值一次；`Each` 取快照、`alt`、`index` 写 `locals`；非集合报错。
- `Function` 参数按 `locals` 声明顺序、缺省值、元数编译期检查、允许递归。
- `Routine` 编译期内联，不产生自己的 `locals`，禁止递归与越界声明。
- 高阶函数（`map/filter/reduce/any/all`）需要的"按名字调用应用 `Function`"入口已定案；P3d 落地。

已落地：`when`、`Branch`、`Each`（快照、`alt`、`index`、`it`）、`Match`、
`Function`/`InvokeFunction`、`Routine`/`InvokeRoutine`、`Action`/`InvokeAction`。
`Foreach` / `it_index` 留到 P6。语义语料在 `highorder_core/tests/semantics/flow_*.hola`，
编译错误在 `compile_errors/`，`IterNew`/`IterNext` 有 VM 覆盖。

### P2 失败处理（✅ 已完成）

**范围**：`on_error` / `OnError` / `error` / `Assert`；`PushHandler`/`PopHandler`/`Raise`；
错误分类、错误码、失败报告（`failure.md` §9–§10）。

**验收**：

- 用户数据错误可捕获；代码错误、预算、取消、panic 不可捕获。
- 处理体不匹配 `when` → 上抛；`rethrow: true` → 处理完继续上抛；处理体自身失败不再进自己。
- 失败命令的 `into:` 不写入；嵌套 handler 就近接住。
- 报告含 `code/message/command/location/details/trace`；位置来自编译期。

已落地：`PushHandler`/`PopHandler`/`Raise`、`on_error` 三种写法、`OnError.when`/
`rethrow`、`error` 根变量、`Assert`（不可捕获）、host 错误码与 error 对象。
语料在 `semantics/failure_*.hola`、`runtime_errors/assert_*.hola` 与 `compile_errors/`。
顶层失败报告 JSON 与 HTTP 状态映射已在 P8 接入 HTTP/WS 执行失败。

### P3.5 多文件编译单位（✅ 已完成）

**范围**：`compile_sources(&[(FileId, &str)])`、目录递归、全局声明表、重名检查、
file id；CLI 位置参数接受文件或目录。

**验收**：文件顺序/目录无语义；重名报两处位置；空目录报错；点文件与符号链接跳过。

已落地：`compile_sources`、`ObjectNode.file`、`Unit` 多源表、目录递归加载
（跳过点文件/符号链接、空目录报错）、`run`/`serve` 接受目录；语料在
`highorder_core/tests/multi_file.rs`。`Shape`/`Schema` 的声明合并随 P4。

### P4 数据模型 + 查询 + 事务（Memory 先行，进行中）

**顺序**：

1. `patch` / `unset`；
2. `Shape`/`Schema`/`Property`/`Enum` 注册表与 `data_type` 校验；
3. `Memory` 槽位（`GlobalGet`/`GlobalSet` 终于有生产者）；
4. `Load`/`Save`/`Update`、`_id`；
5. `CreateObject`/`UpdateObject`/`DeleteObject`；
6. `Query`（谓词 + 参数表、可下推子集、稳定排序/分页/`total_into`）；
7. `Aggregate`、`LocalValue`；
8. `Transaction`（进入前求值清单、回滚、幂等键）；
9. `Validate`（依赖 `Shape` 基线）。

**验收**：读侧合成、未声明键、缺失 vs `null`；排序末尾追加 `_id`；聚合空集语义；
事务步骤禁止 `when`/`on_error`；预算/取消只在进入前生效。

已落地：`Memory` + `Shape`/`Schema` 声明、`Load`/`Save`/`Update`、
`CreateObject`/`UpdateObject`/`DeleteObject`（`_id`/`_version`）、`patch`/`unset`、
`LocalValue`、`Query.from`+`filter`+`into`（Memory）。
`Transaction` 已支持 Memory 快照/提交/回滚、两种步骤写法、白名单、`into.results`；
步骤级 `when`/`on_error`/`into` 被拒绝，因此步骤之间不可观察彼此结果。
`Query` 已支持 filter、单/多键稳定排序、limit/offset、total_into。
写入校验（`required`/类型/`Enum`/`default`/`unique_keys`）与读侧 `default`/`null`
合成已实现。`Schema.index` 解析但当前实现忽略（规范允许）；`Aggregate` 已实现。
`Validate` 已支持 required/长度/min/max/equals/required_if/format/pattern；
`shape:` 复用完整的 `Property` 约束基线。
`Transaction` 已支持快照/回滚、子对象与 `steps:`、步骤白名单、`into.results`，
并拒绝步骤级 `when`/`on_error`/`into`（因此步骤之间不可观察彼此结果）；
`idempotency_key` 通过 Store 保留表跨执行去重。
`Property` 的长度/范围/`pattern`/`format` 约束已接入写入校验与 `Validate.shape`。
`Property.unique` 与 `ValidateLocals` 兼容写法也已落地。
`Property.validate` / `Validate.validate` 已接 `Function`；`Store`/`Session` 已实现。

### P5 Store + Session + Migration（✅ 已完成）

已完成：`Session` / `Store` 声明、`session.` / `object.` 地址、跨容器重名检查、
多块同名声明合并；P4 数据动词可在三种地址上运行。`Session` / `Store` 已支持跨执行
快照（`App::execute_with_data`），`highorder --session/--store FILE` 用 JSON
文件保存；行 `_id` 会跟随已有行继续分配。HTTP `/run` 已用 `ho_session` cookie
接入请求级会话，并在进程内共享 Store 快照。
`ClearSession` / `Logout` 已接通（重置每个 `session.*` 槽），`Logout` 会让 `/run`
返回过期 cookie 并丢弃服务端快照。
Session TTL/容量（LRU 淘汰）已接入 `AppState`。
`user` 只读根变量与默认匿名对象已落地，支持 `App::execute_with_context` 注入；
`StoreBackend`（内存/JSON）可替换，`highorder migrate` 已支持顺序、分批、暂停、幂等、
记账与空库基线。宿主真实认证接线与迁移失败逐行 ID 报告留作加固项。

**范围**：`Store` 后端、`Session` 后端与宿主接口、`user` 注入、`Logout`/`ClearSession`、
`Migration` 与 `highorder migrate`。

**验收**：Store 复用 P4 全部 conformance；进程重启持久化；`if_version`/`unique_keys` 冲突；
会话 TTL/重签/容量；迁移顺序、幂等、分批、记账、空库基线、部分失败留在 `pending`。

**新增语料**：Store/Session/迁移 ≥ 100、崩溃恢复、100k 行性能基线。

### P6 Page 服务端 + Serve/Service/WS + UI（✅ 服务端完成）

已完成：`Page` 编译成合成渲染 Program，子对象属性求值，输出
`{ kind, type, props, children }` 协议树；`Page.name`/`Page.route` 唯一性检查；
`serve` 为每个 Page 建独立 App，按路由返回 JSON，同会话 revision 递增；
`Foreach` 展开、`it`/`it_index`、`meta` 求值、`visible` 隐藏、`hooks.load` 与
`DataTable.data → props.rows`、`events` POST、`meta`/`values`、`effects`、
`Page.valid`/`refresh`、`open_modal` 的 Modal 树、`ComponentUse` 静态内联、
`Accept: text/html` 入口 shell、基础 `Service` HTTP 端点、`/_ho/api/call` 与
`Serve.website/static/websocket`、`/_ho/api/ws` call/reply、Service `auth:required`
、Page 通配路由、`values` 输入过滤、`website.fallback` 与 WS topic 推送已接入。

**范围**：`Page` 编译与路由、一次渲染、`events`/`meta`/`values`/`revision`、`effects`、
`hooks`；`/_ho/` 端点；`Serve`/`Service`/WebSocket；剩余 UI 对象。

**验收**：Page golden（两次渲染除 `revision` 外相同、`Foreach` 行内 `meta`、`visible:false`、
`DataTable` + `Query`、输入保留、乱序 revision、`ShowModal` effects、坏树拒收）；
HTTP 矩阵与 `serve.md` §6 一致；Service 的 HTTP/WS 同结果；UI 对象有映射表。

**新增语料**：Page ≥ 40、HTTP ≥ 30、Service ≥ 20、Serve ≥ 15、WS ≥ 10、客户端 ≥ 40、
UI 契约 ≥ 30、e2e ≥ 12。

### P7 工具链与编辑器（✅ 已完成）

**范围**：多文件 CLI、`highorder build`、`--watch`（可选）、编辑器语义诊断、
native/wasm 同语料。

**验收**：同一批语法语料在 native 与 wasm 下 AST/诊断一致；未知属性/对象有诊断；
构建产物 round-trip 后执行结果一致。

已落地：CLI 去掉 `run`/`serve` 子命令，位置参数是唯一编译输入；只有
`Program` 时到控制台，声明了 `Page`/`Service`/`Modal`/`Serve` 就默认起服务
（即使同时有 `Program`）；`--program` 显式指定控制台入口并覆盖这个默认，
`--serve` 强制服务模式；`--program` 是控制台覆盖，`migrate` 仍是子命令。
`highorder build` 已能校验输入并写 `.hob`（v2 为序列化 `Unit` 的编译产物，格式见
[artifact.md](./artifact.md)），
`.hob` 可直接交给同一个 CLI，round-trip 与源码执行一致；`--watch` 已按内容指纹
重跑 Program 或重启服务，编译/运行错误不退出监听。

编辑器语义诊断已覆盖：`{{ ... }}` 调用名、命令位置的未知对象、未知顶层对象、
闭合对象的未知属性；编译器在 lowering 前跑同一个 `semantic::check`，wasm 的
diagnostic 表直接复用它的消息与 span。`Function.name` 自动允许，`map`/`filter`
等编译器 lowering 的名字放行；`Page`/UI 子树保持开放，不做对象/属性猜测。
native/wasm 有同一输入的消息/span 对照测试。

验收已满足：语法语料共享同一棵树；未知属性/对象有诊断；`.hob` round-trip 与源码
执行一致；`--watch` 已接入。`.hob` v2 已把 `Unit` 序列化进产物，加载时不重新编译；
v1 仍按输入包读取。

### P8 一致性与加固

- `spec-status.md`、`expressions.md §9`、`registry.rs`、语料四方对齐；
- 覆盖率报告：spec 章节 → 用例数；✅ 无用例 → CI 失败；
- `vm-testing.md §3.1` 的"无生产者"列表随阶段减少；
- `.hob` 的 `Unit` 序列化版本；✅ v2 已落地（见 [artifact.md](./artifact.md)）；
- fuzz（tokenizer/parser/VM）、Miri、bench、CI 分片。

已落地：`scripts/spec-coverage.required` 门禁、`spec-status`/`registry`/`vm-testing`
对齐、`fuzz/` 五个 target + `scripts/fuzz-smoke.sh`、Miri 扩到 compiler/system/wasm、
parser/compiler/VM bench 与 `scripts/bench.sh`、CI 按 crate 分片并加 fuzz/bench job、
`FailureReport` 接入 HTTP/WS 执行失败。P6 语料已补前两批：`tests/pages/` 41 条
Page golden（含 30 个 UI 名称），门禁要求 `page.md §2` 至少 40 条；`tests/http/`
31 条请求/响应矩阵（Page GET、Service、auth、404、健康检查），门禁要求
`serve.md §6` 至少 30 条；`tests/services/` 20 条 Service 端点（方法、结果类型、
auth、坏请求、`/_ho/api/call` 信封），门禁要求 `service.md §3` 至少 20 条；`tests/serve/` 15 条静态站点/文件、fallback、缓存与保留前缀，
门禁要求 `service.md §2` 至少 15 条；`tests/ws.rs` 10 条真实 WebSocket 测试（call、结果类型、
auth、坏信封、订阅、推送、取消订阅、payload 边界）；`tests/ui-contract.test.jsx` 从
Page golden 收集 38 个 UI 名称并逐个要求注册组件，`tests/visual-mapping.test.jsx`
逐项渲染 56 个对象（含 `Unknown` 保留 children 的兜底）；e2e 补到 14 条（健康检查、
保留前缀、入口脚本、深链接 query）。Store/Session 并发已加进程内 Store 事务锁：
`AppState::lock_store` 覆盖读快照 → 执行 → 写回，单进程不再丢更新；`--store`
启动时加 `.lock` 排它文件锁，第二个进程直接失败，不允许两个进程服务同一个 app；Session 保持
last-write-wins，但不同会话互不覆盖，并新增 64 路并发 id/写入测试；`.hob` v2 序列化
`CompiledFile`/`Unit`，加载走 `load_compiled` 不再读源码重编译，v1 仍可读。
细节见 [hardening.md](./hardening.md)。

## 4. 测试资源怎么放

```text
crates/highorder_core/tests/
  semantics/         # 程序 → 控制台输出
  compile_errors/    # 程序 → 编译失败消息与位置
  runtime_errors/    # 程序 → 运行期失败消息与位置
  data/              # Shape/Schema/CRUD/Query/Transaction（P4 起）
  pages/             # Page + 渲染树 golden（P6 起）
  http/              # 请求/响应 golden（P6 起）
  fixtures/          # 确定性种子数据
  common/mod.rs      # 头部解析与断言
```

一个用例的头部：

```hola
// spec: flow.md §3.1
// tags: flow each snapshot index
// output:
// saved a
// saved b
Program { ... }
```

```hola
// spec: types.md §3.3
// tags: runtime numbers division
// error: divide by zero
// at: 1:33
Program { ... }
```

规则：

- `// spec:` 必填，指向 `docs/hola/` 里的文件与章节；`scripts/spec-coverage.sh` 检查。
- `// tags:` 用于分组，不参与断言。
- 语义用例用 `// output:` / `// input:`；失败用例用 `// error:` / `// at:`。
- 涉及时间/随机/会话/存储的用例必须带 `setup:`（P4 起），由夹具注入。
- 批量笛卡尔积写表格再生成，不手写几百个文件。

## 5. 对象注册表怎么用

`crates/hola_bytecode/src/registry.rs` 是对象清单的唯一数据源：

- 新增对象时先加一行（名字、类别、状态、`doc`/`section`），再写文档与实现；
- 编译器对 `Status::Specified` 的名字给 "specified but not implemented yet"，
  而不是 "no function named"；
- `highorder_core::functions` 的测试断言"安装集 == `implemented_callables()`"；
- `hola_bytecode` 的测试断言每个 `doc` 文件存在。

## 6. 动手前要先拍的决定

| 决定 | 影响 |
|---|---|
| `Schema` 引用完整性 | Store 布局 |
| `decimal` 表示、`number` 谓词、`float` 无面量后的迁移 | 值层、JSON、`data_type` |
| `Aggregate.group_by` 多字段结果键 | 查询契约 |
| `filter` 嵌套字段 | 查询子集与存储布局 |
| `Each.as`、`Match` 进命令位置 | 流控语法 |
| 会话传输（cookie 名、签名、TTL） | 宿主实现 |
| 错误码治理 | 跨端契约 |
| `SetSession`/`ConditionCheck` 兼容期限 | 编译器兼容层 |

## 7. 相关文档

- [spec-status.md](./spec-status.md)：定义完成度
- [vm-testing.md](./vm-testing.md)：测试分层与指令覆盖
- [modules.md](./modules.md)：编译输入集合
- [failure.md](./failure.md)：失败报告形状
