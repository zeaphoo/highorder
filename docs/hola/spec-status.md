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
| 作用域与上下文变量 | [expressions.md](./expressions.md) §6 | ✅ `locals`/`user`/`it`/`error`；📝 `values`/`meta`/`it_index`（[page.md](./page.md) §4） |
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
| 事件 / 钩子 | [builtin-objects.md](./builtin-objects.md) §6 | 📝 形状已定义，未实现（无渲染器） |
| `Action` / `InvokeAction` | §3.5、§5.2 | ✅ 已实现（`InvokeAction`、`ExecuteAction` 兼容写法仍 📝） |
| `Function`（纯函数） | §3.6 | ✅ 参数即 `locals`、元数编译期检查，见 [flow.md](./flow.md) §4.1 |
| `Query` / `Aggregate` | [query.md](./query.md) | `Query`（from/filter/order_by/limit/offset/total_into/into）✅（Memory）；`Aggregate`/`Schema.index` 📝 |
| `LocalValue` | [query-objects.md](./query-objects.md) §1.2 | ✅ `field` 读取 `locals`（支持点分路径） |
| `CreateObject` / `UpdateObject` / `DeleteObject` | [data-objects.md](./data-objects.md) §3 | ✅ Memory 上实现；Store/Session 与字段校验 📝 |
| `Load` / `Save` / `Update` | [data-model.md](./data-model.md) §6.1 | ✅ Memory 上实现 |
| `Transaction` | [data-objects.md](./data-objects.md) §4 | ✅ Memory 快照/回滚、两种步骤写法、白名单、`results`；幂等键与 Store 事务 📝 |
| 数据模型（`Shape`/`Schema`/`Property`/`data_type`/`_id`/版本/权限）与三个容器（`Memory`/`Session`/`Store`） | [data-model.md](./data-model.md) | `Memory` + Shape/Schema + `_id`/`_version` + 写入校验 + 读侧合成 ✅；`Session`/`Store` 声明与地址 ✅；跨执行快照、JSON/内存可替换后端、HTTP cookie 会话 ✅；引用完整性未定 |
| 迁移（`Migration`、`pending`、分批/幂等/记账、空库基线） | [migration.md](./migration.md) | ✅ 合成单批 Program、`highorder migrate`、顺序/幂等/记账/基线/暂停、失败行 ID 报告 |
| `Format` / `Expr` | [query-objects.md](./query-objects.md) §1.5 | 📝 模板语法已定义；`DatetimeFormat` ❓（没有日期类型） |
| 失败（`on_error` / `OnError` / `error` / `Assert`） | [failure.md](./failure.md) | ✅ 已实现：分类、同形形式、冒泡、`when`/`rethrow`、`Assert` 不可捕获；顶层失败报告 JSON 📝 |
| 模块与应用（编译输入、全局名字、无 `Import`） | [modules.md](./modules.md) | ✅ 文件/目录输入、递归收集、全局 `Function`/`Action`/`Program` 名字；`Shape`/`Schema` 合并随 P4 |
| 流控（`when` / `Branch` / `Each` / `Function` / `InvokeFunction` / `Routine` / `InvokeRoutine` / `Match` / `Action`） | [flow.md](./flow.md) | ✅ 已实现；`Foreach` / `it_index` 随 P6；容器级 `on_error` 随 P2 |
| `Page` 应用：URL → 渲染树 → 客户端渲染 → 事件回传 | [page.md](./page.md) | 📝 页面即 URL、`name`/`meta`/`values`、`effects`、`revision`、全量树 + diff 已定义；服务端未实现（渲染树协议与渲染器 ✅） |
| `Page` / `Modal` / `Component` / `ComponentUse` | [builtin-objects.md](./builtin-objects.md) §3 | 📝 属性表 + [page.md](./page.md) §2.1 的展开规则；`Modal` 只能随 `ShowModal` 的 `effects` 下发（§6.1） |
| UI 对象（54 行 / 55 个名字） | [ui-objects.md](./ui-objects.md) | 📝 属性→组件映射、`style` 映射、`Unknown` 兜底已定；一半对象已接入（`webclient-react`） |
| `Foreach` / `Match` | [query-objects.md](./query-objects.md) §1 | `Match` ✅；`Foreach` 📝 随 P6（`it` 绑定/`alt` 已由 `Each` 验证） |
| `Validate` | [builtin-objects.md](./builtin-objects.md) §5.3 | 常用规则（required/长度/min/max/equals/required_if/format/pattern）与错误码 ✅；`shape:` 复用 `Property` 基线 ✅；`ValidateLocals` ✅；`validate:` 📝 |
| `ConditionCheck` | §5.3 | 📝 定义为 `when` 的兼容写法（[flow.md](./flow.md) §2.2），未实现 |
| 导航/界面命令（`RouteTo`/`ShowModal`/…） | §5.4 | 📝 服务端执行、结果变响应的 `effects`（[page.md](./page.md) §6）；未实现 |
| 会话与身份（`Session` / `user` / `Logout` / `ClearSession`） | [session.md](./session.md) | `Session` 容器、跨执行快照、HTTP cookie 会话 ✅；`ClearSession`/`Logout` 重置与 cookie 失效 ✅；TTL/容量 ✅；`user` 身份清理/登录重签 🟡 |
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
| 服务端：`POST /run` | [vm-migration.md](./vm-migration.md) P8.12 | ✅ 最小形态（无输入、返回字符串）；**将改名到 `/_ho/api/call`**（[serve.md](./serve.md) §3） |
| 服务：`/_ho/` 保留前缀、端点、SPA fallback | [serve.md](./serve.md) | 📝 前缀、硬性规则、端点已定义；服务端仍用旧路径 |
| `Serve` / `Service` / WebSocket | [service.md](./service.md) | `Service` HTTP + call/WS + `auth:required` + topic 推送 ✅；`Serve.website/static/websocket/fallback` ✅；static cache/UI 契约 📝 |
| 进程级全局（所有会话共享的可变状态） | —— | ❌ **不做**：`GlobalGet`/`GlobalSet` 是 `Memory` 的执行级槽位（[data-model.md](./data-model.md) §12），不是跨请求全局；要共享就进 `Store` |
| 会话 | [session.md](./session.md) §2 | 📝 定义完成，未实现 |
| 身份（`user`） | [session.md](./session.md) §3 | ✅ 默认匿名对象 + `execute_with_context` 注入；HTTP 认证 📝 |
| 权限 | [data-model.md](./data-model.md) §11 | 📝 明确"不在语言层表达，由宿主判断" |

## 4. 编辑器

| 主题 | 出处 | 状态 |
|---|---|---|
| 编辑器跑同一个解析器（wasm） | [editor-support.md](./editor-support.md) | ✅ |
| 高亮 / 折叠 / 诊断 | 同上 | ✅（诊断 = 语法错误） |
| 增量解析 | editor-support.md §6 | ❓ 记了做法，未实现 |
| 语义诊断（未知属性等） | 同上 | ❓ 需要对象注册表 |

## 5. 要动手时，先补哪个定义

按"卡住实现的程度"排序：

1. ~~**流控能不能落地**~~ ✅：`when` / `Branch` / `Each` / `Function` / `Routine` /
   `Match` / `Action` 已落地；下一步是 P2 失败处理（[roadmap.md](./roadmap.md)）。
2. **`Page` 的服务端执行**（📝，定义已齐）：定义在 [page.md](./page.md)，缺的只是实现 ——
   服务端把 `elements` 求值成一棵渲染树、`name`/`meta` 的事件路由、`effects`。它仍是唯一
   让 `Page`/UI/事件整条链路悬空的一层。
3. **进程级全局**（❓）：跨请求的两档已经定义（`Session` 按会话、`Store` 永久），
   但"所有会话共享的一份可变状态"还没有——`Store` 大概够用，先不做。
4. **`Schema` 的引用完整性**（📝 缺一条）：影响 store 的实现形状。模式演进已定，见
   [migration.md](./migration.md) 与 [data-model.md](./data-model.md) §4.4。
5. **值层函数**（✅ 字符串/集合/数字显示 + `bigint`/`decimal`）：已落地；下一步是
   正则（P3c），见 [roadmap.md](./roadmap.md)。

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
