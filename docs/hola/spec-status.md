# 规范状态：哪些东西已经定义

这份清单回答一个问题：**文档里提到的东西，是"定好了"还是"只是出现过"？**

它存在的原因是有一段时间文档里混着三种东西：已经实现并测试的（`Program`、
`ConsoleOut`、`Fetch`）、写得像规范但没实现的（`UpdateObject`、`Page`、`Foreach`），
以及只有一行表格名字的（`Variable`、`Thing`）。读者无法区分。本清单把三者分开，
并按"要动手实现之前，定义是否已经够用"排序。

图例：**✅ 定义 + 实现** ｜ **📝 定义完成，未实现** ｜ **❓ 定义不足**（有名字/有参数，
缺语义或前提）

## 1. 语言与运行时

| 主题 | 出处 | 状态 |
|---|---|---|
| 词法与文档结构（对象、属性、列表、注释） | [grammar.ebnf](./grammar.ebnf)、[language-spec.md](./language-spec.md) | ✅ 语料可执行（`hola_parser/tests/syntax/`） |
| 表达式（运算、优先级、`??`/`?:`/`?.`、切片、调用、`is`/`as`） | [expressions.md](./expressions.md) | ✅ 语料 + 语义用例 |
| 值类型（7 种、相等、真值、显示、转换、`null` 传播） | [types.md](./types.md) | ✅ 语义用例（`highorder_core/tests/semantics/`） |
| `bigint` / `decimal` | [types.md](./types.md) §9.1–9.4 | ✅ 字面量、精确提升、任意精度、默认 34 位 half-even 除法、JSON 精确解析；📝 显式 `divide(a,b,precision,mode)`；语料在 `highorder_core/tests/numerics.rs` |
| 声明而非语句、`into:` 绑定 | [design.md](./design.md) §2、§2.1 | ✅ 语义用例 |
| 作用域与上下文变量 | [expressions.md](./expressions.md) §6 | ✅ `locals`/`user`/`it`/`it_index`/`error`/`values`/`meta`（[page.md](./page.md) §4） |
| 纯函数（`len`/`str`/…/`coalesce`） | [builtin-objects.md](./builtin-objects.md) §7 | ✅（11 个）+ ✅ 值层字符串/集合/显示/正则/高阶函数（`values.md` §2/§3/§4/§5/§7）+ 📝 日期 |
| 值层：字符串 / 集合 / 数字显示 | [values.md](./values.md) §2、§3、§5 | ✅ 已实现，语料在 `highorder_core/tests/values.rs` |
| 值层：高阶函数 / 日期 | [values.md](./values.md) §4、§6 | `map`/`filter`/`reduce`/`any`/`all` ✅（静态 `Function` 名）；日期缺类型 📝 |
| 值层：正则 | [values.md](./values.md) §7 | ✅ `matches`、`Property.pattern`、`Validate.pattern` 与字面量编译期校验已实现 |
| 命令 = `Call`、一次 `Await` | [design.md](./design.md) §4、[vm-async.md](./vm-async.md) | ✅ |

## 2. 内置对象

| 主题 | 出处 | 状态 |
|---|---|---|
| `Program` / `ConsoleOut` / `ConsoleInput` | [io-objects.md](./io-objects.md) | ✅ |
| `Fetch`（含 TLS、`as: "json"`） | [net-objects.md](./net-objects.md) | ✅ |
| 事件 / 钩子 | [builtin-objects.md](./builtin-objects.md) §6 | ✅ 服务端 `events` → 合成 handler Program、`hooks.load.handlers`、`meta`/`values`；客户端视觉映射仍 🟡 |
| `Action` / `InvokeAction` | §3.5、§5.2 | ✅ `InvokeAction` 已实现；`ExecuteAction` 兼容写法仍 📝 |
| `Function`（纯函数） | §3.6 | ✅ 参数即 `locals`、元数编译期检查，见 [flow.md](./flow.md) §4.1 |
| `Query` / `Aggregate` | [query.md](./query.md) | ✅ `Query`（from/filter/order_by/limit/offset/total_into/into）与 `Aggregate`；`Schema.index` 解析但实现忽略 |
| `LocalValue` | [query-objects.md](./query-objects.md) §1.2 | ✅ `field` 读取 `locals`（支持点分路径） |
| `CreateObject` / `UpdateObject` / `DeleteObject` | [data-objects.md](./data-objects.md) §3 | ✅ Memory/Session/Store；字段校验、`if_version`、`unique` 已实现 |
| `Load` / `Save` / `Update` | [data-model.md](./data-model.md) §6.1 | ✅ Memory 上实现 |
| `Transaction` | [data-objects.md](./data-objects.md) §4 | ✅ 快照/回滚、两种步骤写法、白名单、`results`；`idempotency_key` 📝 |
| 数据模型（`Shape`/`Schema`/`Property`/`data_type`/`_id`/版本/权限）与三个容器（`Memory`/`Session`/`Store`） | [data-model.md](./data-model.md) | `Memory` + Shape/Schema + `_id`/`_version` + 写入校验 + 读侧合成 ✅；`Session`/`Store` 声明与地址 ✅；跨执行快照、JSON/内存可替换后端、HTTP cookie 会话 ✅；引用完整性未定 |
| 迁移（`Migration`、`pending`、分批/幂等/记账、空库基线） | [migration.md](./migration.md) | ✅ 合成单批 Program、`highorder migrate`、顺序/幂等/记账/基线/暂停、失败行 ID 报告 |
| `Format` / `Expr` | [query-objects.md](./query-objects.md) §1.5 | 📝 模板语法已定义；`DatetimeFormat` ❓（没有日期类型） |
| 失败（`on_error` / `OnError` / `error` / `Assert`） | [failure.md](./failure.md) | ✅ 分类、同形形式、冒泡、`when`/`rethrow`、`Assert` 不可捕获；顶层失败报告覆盖 HTTP/WS，CLI 仍文本 |
| 模块与应用（编译输入、全局名字、无 `Import`） | [modules.md](./modules.md) | ✅ 文件/目录输入、递归收集、全局 `Function`/`Action`/`Program` 名字；`Shape`/`Schema` 合并随 P4 |
| 流控（`when` / `Branch` / `Each` / `Function` / `InvokeFunction` / `Routine` / `InvokeRoutine` / `Match` / `Action`） | [flow.md](./flow.md) | ✅ 已实现；`Foreach` / `it_index` 随 P6；容器级 `on_error` 随 P2 |
| `Page` 应用：URL → 渲染树 → 客户端渲染 → 事件回传 | [page.md](./page.md) | ✅ 服务端渲染树、`revision`、事件/`effects`、`valid`/`refresh`、Modal、通配路由；客户端视觉映射仍 🟡 |
| `Page` / `Modal` / `Component` / `ComponentUse` | [builtin-objects.md](./builtin-objects.md) §3 | ✅ 服务端编译与渲染；`Modal` 随 `ShowModal` 的 `effects` 下发；客户端视觉映射 🟡 |
| UI 对象 | [ui-objects.md](./ui-objects.md) | 子对象语法 + 服务端通用树 + Page golden 全部名称契约测试 ✅；56 个对象有视觉映射；`Qrcode`/`Clock` 等保真度仍待补 🟡 |
| `Foreach` / `Match` | [query-objects.md](./query-objects.md) §1 | ✅ `Match` 命令分支；`Foreach` 服务端展开、`it`/`it_index`/`alt`/`meta`/`visible` |
| `Validate` | [builtin-objects.md](./builtin-objects.md) §5.3 | ✅ 常用规则（required/长度/min/max/equals/required_if/format/pattern）、错误码、`shape:` 基线、`ValidateLocals`；`validate:` 接 Function 📝 |
| `ConditionCheck` | §5.3 | 📝 定义为 `when` 的兼容写法（[flow.md](./flow.md) §2.2），未实现 |
| 导航/界面命令（`RouteTo`/`ShowModal`/…） | §5.4 | ✅ 服务端执行并写入 `effects`（`alert`/`navigate`/`refresh`/`open_modal`/`close_modal`），WS topic 同路径 |
| 会话与身份（`Session` / `user` / `Logout` / `ClearSession`） | [session.md](./session.md) | ✅ 容器、跨执行快照、HTTP cookie 会话、`ClearSession`/`Logout`、TTL/容量、匿名 `user`；真实认证接线/登录重签 🟡 |
| `Enum`（字段值域） | [data-model.md](./data-model.md) §2.3 | ✅ 与 `Property` 一起校验；演进文档已定义 |

**已从默认对象里删除**：`DataFormat` / `DataFilter` / `DataExtract`、`Config` / `RouteConfig`、
`Resource` / `Attribute`。它们只有属性表、没有语义，保留就是给读者一个假前提（`Modal.locals_format`
随之删除）。需要“从当前数据生成 locals”就写 `locals` + `{{ }}`；应用级配置归宿主，
不进入语言层。

## 3. 运行时能力

| 主题 | 出处 | 状态 |
|---|---|---|
| VM 可进 tokio 任务、取消、预算 | [vm-migration.md](./vm-migration.md) P8 | ✅ |
| 异步：命令返回一个 `Future`，一次 `await` | [vm-async.md](./vm-async.md) | ✅ |
| 指令集（67 条） | [vm-architecture.md](./vm-architecture.md) | ✅ 实现；`IterNew`/`IterNext` 随 `Each` 有了生产者，剩余无生产者项见 [vm-testing.md](./vm-testing.md) §3.1 |
| 服务端：`/_ho/api/call`（旧 `POST /run` 保留） | [serve.md](./serve.md) §3 | ✅ 信封 `{ v, ok, data }` / `{ v, ok:false, error }`，`/run` 仍为兼容端点 |
| 服务：`/_ho/` 保留前缀、端点、SPA fallback | [serve.md](./serve.md) | ✅ 保留前缀、`/_ho/api/call`、`/_ho/api/health`、`/_ho/api/ws`、HTML shell、SPA fallback |
| `Serve` / `Service` / WebSocket | [service.md](./service.md) | ✅ `Service` HTTP + call/WS + `auth:required` + topic 推送；`Serve.website/static/websocket/fallback/cache` |
| 进程级全局（所有会话共享的可变状态） | —— | ❌ **不做**：`GlobalGet`/`GlobalSet` 是 `Memory` 的执行级槽位（[data-model.md](./data-model.md) §12），不是跨请求全局；要共享就进 `Store` |
| 会话 | [session.md](./session.md) §2 | ✅ `Session` 容器、跨执行快照、cookie、TTL/容量 |
| 身份（`user`） | [session.md](./session.md) §3 | ✅ 默认匿名对象 + `execute_with_context` 注入；HTTP 认证 📝 |
| 权限 | [data-model.md](./data-model.md) §11 | 📝 明确"不在语言层表达，由宿主判断" |

## 4. 编辑器

| 主题 | 出处 | 状态 |
|---|---|---|
| 编辑器跑同一个解析器（wasm） | [editor-support.md](./editor-support.md) | ✅ |
| 高亮 / 折叠 / 诊断 | 同上 | ✅ 语法错误 + 语义错误（调用、命令/顶层对象、闭合属性） |
| 增量解析 | editor-support.md §6 | ❓ 记了做法，未实现（P8 可选） |
| 语义诊断（未知属性等） | 同上 | ✅ `hola_compiler::semantic::check`，与编译器同一 pass；开放 UI 对象不检查 |

## 5. 当前剩余决策

P8 的加固项，按"卡住实现的程度"排序：

1. **`Schema` 的引用完整性**（📝 缺一条）：影响 Store 布局；模式演进已定，见
   [migration.md](./migration.md) 与 [data-model.md](./data-model.md) §4.4。
2. **顶层失败报告 JSON**：HTTP/WS 已共用 `highorder_core::failure::FailureReport`；
   CLI 仍按人读文本输出，若要脚本化再加入 `--json`。
3. ✅ **`.hob` 的 `Unit` 序列化**：v2 已序列化 `CompiledFile`/`Unit`，v1 仍按源码
   输入包读取；字段见 [artifact.md](./artifact.md) §5、§8。
4. **进程级全局**（❓）：跨请求的两档已经定义（`Session` 按会话、`Store` 永久），
   "所有会话共享的一份可变状态"先不做。
5. **编辑器加固**：开放 UI 对象仍不猜属性表；增量解析仍是可选优化。

## 6. 维护规则

- 新增一个对象时，先在 `crates/hola_bytecode/src/registry.rs` 里加一行（名字、类别、
  状态、规范位置），再写对象文档，最后写实现与用例 —— 顺序反了就会出现
  "100 个对象、4 个实现"这种局面；
- 一个 `❓` 变成 `📝` 的条件是：**参数、语义、失败方式、可见性**四件都写了；
- 一个 `📝` 变成 `✅` 的条件是：有可执行用例，并且用例带 `// spec:` 指向本文档
  对应的章节（`hola_parser/tests/syntax/`、`highorder_core/tests/semantics/`、
  `compile_errors/`、`runtime_errors/`，或对象自己的集成测试）；
- 先做哪一层、每层要补多少语料，见 [roadmap.md](./roadmap.md)；
- `scripts/spec-coverage.sh` 会拒绝没有 `// spec:` 的语料。本清单与注册表不一致时，
  以注册表为准并同时修正两处。
