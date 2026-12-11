# 模块与应用：一次编译的输入集合

本文定义**哪些文件一起编译、名字怎么解析**。这一层**不新增任何语法**。

> 状态：**已实现**（编译输入、全局 `Function`/`Action`/`Program` 名字、目录递归）。命令行那一段（§7）仍可能随工具演进而变；
> 其余几节是语言层的约定。

## 1. 结论：没有 `Import`

先看这门语言怎么引用别的东西：

| 引用写法 | 形态 | 解析成 |
|---|---|---|
| `ComponentUse { name: "user-card" }` | 字符串 | 全局 `Component.name` |
| `InvokeAction { name: "make-done" }` | 字符串 | 全局 `Action.name` |
| `ShowModal { name: "edit" }` | 字符串 | 全局 `Modal.name` |
| `data_type: "address"` | 字符串 | 全局 `Shape.name` |
| `Save { to: "object.todo" }` | 地址 | `Store` / `Memory` 里的名字 |
| `{{ shop.total(a) }}` | 点分标识符 | 全局 `Function.name` |
| `memory.prefs` / `object.todo` | 地址 | [data-model.md](./data-model.md) §1 |

**没有一处是"符号引用"**：没有变量名跨对象、没有 `import` 能把什么带进作用域。
连唯一的标识符引用（`Function`）也是查一张全局表。

`Import` 解决的问题是"符号可见性"，而这里没有符号需要引入。所以模块层只剩两件事：

1. **哪些文件参与一次编译**；
2. **名字不能撞**。

## 2. 编译单位

| 输入 | 含义 |
|---|---|
| 一个 `.hola` 文件 | 这个文件就是整个应用 |
| 一个目录 | 目录下**递归**收集的 `*.hola` 合起来是整个应用 |

两者都是同一个概念：**一次编译的输入集合**，编译成一个 `Unit`。

| 规则 | 规定 |
|---|---|
| 收集条件 | 扩展名 `.hola`；跳过 `.` 开头的文件与目录；**不跟随符号链接**（避免环） |
| 文件之间 | 无顺序、无优先级；声明在哪个文件不影响语义 |
| 文件内部 | 声明顺序也无关（链接时解析）；执行顺序仍然只有文档顺序 |
| 空目录 | 没有 `.hola` 是**错误**，不是空应用 |
| 一个文件多个 `Program` | 合法（`examples/multi.hola` 就是），用 `--program` 选 |

"一次编译"这个词不是修辞：[data-model.md](./data-model.md) §7.1 的声明合并、
§7.2 的跨容器重名、`Shape` 名字进 `data_type` 的编译期检查，全都发生在这一个集合上。

**目录对任何声明都没有语义**，`Migration` 也不例外：迁移放哪都行，它靠 `name` 被
发现（[migration.md](./migration.md) §7）。把迁移放 `migrations/` 只是习惯，换目录
不改变程序——和 `Function` 同一条规则，不开特例。

## 3. 名字与唯一性

| 对象 | 名字空间 | 重名 |
|---|---|---|
| `Shape` | 全局 | 字段不重叠 → 合并；冲突 → 错误（[data-model.md](./data-model.md) §7.1） |
| `Schema` | 全局 | 同上 |
| `Memory` / `Store` 里的名字 | 各自容器 + **跨容器唯一**（§7.2） | 块合并 |
| `Function` | 全局，**点分名**（§4） | 错误 |
| `Migration` | 全局，`name` 也是**顺序**（[migration.md](./migration.md) §6） | 错误 |
| `Action` / `Component` / `Modal` | 全局 | 错误 |
| `Page` | 全局 | `name` 重复 → 错误；`route` 重复 → 错误 |
| `Program` | 全局 | 多个合法（靠 `--program` 选），同名 → 错误 |
| `Routine` | 对象内部 | 不属于这一层（[flow.md](./flow.md) §4.6） |

**一律不做"后定义覆盖"**：那样形状会变成文件顺序相关，`data_type` 的编译期检查也就
做不成了。错就报错，报错带"两个位置"（哪两个文件、哪一行）。

## 4. 分组用点号，不用目录

```hola
Function { name: "shop.total"   … }
Function { name: "shop.discount" … }
```

```hola
ConsoleOut { text: {{ str(shop.total(locals.items)) }} }
```

`Function` 的名字是**点分名**（每段一个 `ident`），与调用点的 `{{ a.b(x) }}` 完全对上
（[expressions.md](./expressions.md) §5.6 允许点分调用）。所以：

- 需要分组时用名字里的点，不需要新的命名空间机制；
- **目录不参与命名**——`shop/total.hola` 和 `total.hola` 里的 `Function` 没有区别。

`Shape` / `Schema` / `Component` 等的 `name` 是字符串，本来就是自由形式，习惯上写
`shop-cart` 这类 kebab 名（因为它们是**被引用的字符串**，不参与表达式解析）。

## 5. 目录结构：不影响语义

推荐布局（只是约定）：

```
shop/
  app.hola            # Memory / Store / Shape / Function / Action
  pages/home.hola
  pages/cart.hola
  components/user-card.hola
```

三条：

1. 移动或重命名文件**不改变程序**（因为名字不来自路径）；
2. 目录名没有语义（`pages/` 下的对象不会自动变成 `Page`）；
3. 重新组织布局不该产生 diff 以外的任何影响——这条是给 agent 的：改结构是安全的。

## 6. 为什么不做 `Import`

| 代价 | 具体冲突 |
|---|---|
| 文件路径进语言 | `Import { file: "../shared/x.hola" }` 让"程序是什么"取决于磁盘布局，与"一个 `.hola` 文件就是一棵可 diff、可生成的对象树"直接矛盾 |
| 与已有的合并规则打架 | `Shape` / `Memory` / `Store` 已定成"链接时合并一次"；两个文件都导入同一个文件，合并一次还是两次？ |
| 需要定义一堆东西 | 解析算法、循环、重复导入、相对基准目录、找不到文件时报错指向哪 |
| 收益为零 | 没有符号可见性可控制；所有引用本来就是名字 |

真的需要"只给某些地方用"时，第一反应应该是：**这东西是不是该拆成 `Component` 或
`Action`**——它们本来就是"有名字的可复用单元"。

## 7. 命令行

位置参数是**编译输入**（文件或目录），执行方式由输入决定，`--serve` 可以覆盖：

```sh
highorder app.hola               # 只有 Program 到控制台；有 Page/Service 等则起服务
highorder app.hola --program main  # 指定 Program：即使有 Page/Service 也到控制台
highorder app.hola --serve       # 强制起服务（只有 Program 也可以走 HTTP）
highorder app.hola --watch       # 改文件后重跑 Program / 重启服务
highorder shop/                  # 目录同理：只有 Program 才到控制台
highorder shop/ --program hello  # 多个 Program 时选一个到控制台
highorder                        # 起服务，但不加载应用（只有 /health）
highorder build app.hola         # 校验并写 app.hob
highorder app.hob                # 跑构建产物；应用仍然自动起服务
highorder migrate app.hola --store data.json
```

| 参数 | 含义 |
|---|---|
| 位置参数（可选） | 编译输入：`.hola` 文件或目录 |
| `--serve` | 强制起 HTTP 服务，即使输入只有 `Program` |
| `--watch` | 监听输入；控制台重新执行，服务重启；错误不退出监听 |
| `--program <name>` | 指定控制台入口；即使输入是应用也不起服务 |
| `--session` / `--store` | 控制台执行用的 JSON 快照；`--store` 也给服务端用 |
| `--host` / `--port` / `--assets` / `--log` | 服务端参数 |

### 7.1 构建产物

`highorder build INPUT [-o OUTPUT]` 先按正常路径编译一次（所以错误在构建期暴露），
再写一个 `.hob` 文件；`INPUT` 可以是文件或目录，输出默认是输入换 `.hob` 扩展名。
`.hob` 可以再作为位置参数交给同一个 `highorder`：控制台、Page、Service、迁移
都走原来的入口规则，不需要另一套参数。

v1 的 `.hob` 是**带版本号的输入包**：JSON 里保存原文件名与源码、`Serve` 相对路径
用的基准目录，以及构建时的程序/页面/服务/迁移清单。加载时重新编译，因此
round-trip 执行结果与源码一致；它不是缓存，改了源码不会悄悄改变产物。字段级
规范见 [artifact.md](./artifact.md)。

以后的格式版本可以把源码替换成序列化的 `Unit`，版本号已经在文件里；在做到那一步
之前，不把 v1 叫做“字节码产物”。

### 7.2 监听模式

`--watch` 只适用于运行输入（不能和 `build` / `migrate` 子命令一起用）。它每 250ms
比较一次输入集合的内容指纹：

- 输入是目录时，新增、删除、改名、改内容都会触发；
- 输入是 `.hob` 时，监听产物的单个文件；
- 控制台程序重新执行；应用重启 HTTP 服务；
- 编译或运行失败只打印错误并继续监听，下一次改动再重试。

监听不依赖文件系统事件，因此编辑器“先删后写”的保存方式不会丢事件；代价是轮询
期间会读取输入文件。

> 这一段是**最可能变**的：工具还在长（`build`、`watch`、默认端口、配置文件都可能加）。
> 语言层只依赖一句"存在一个编译输入集合"，不依赖命令名。

## 8. 实现要提供什么

| 层 | 工作 |
|---|---|
| 语法 | **零**（不加对象、不动 `grammar.ebnf`） |
| 编译器 | `compile_sources(&[(FileId, &str)])`：先收集全部顶层声明建全局表，再逐一编译 |
| 名字解析 | `FunctionRegistry` 从"宿主声明"扩成"宿主 + 应用内 `Function`"；重名检测 |
| 字节码 | 调试信息要带 **file id**，否则多文件的报错说不出是哪个文件（现在只有字节偏移与名字） |
| CLI | 位置参数接受文件或目录；目录递归收集（§2 的规则） |
| 错误 | 重名报"两个位置"；`Shape` 冲突报字段与类型；空目录报错 |

## 9. 将来可能的

- **增量编译 / 缓存**：现在一次全编。变慢时的第一刀是让 `Component` 成为编译单元边界，
  但那要缓存与依赖图，不是语言层的事；
- **`highorder build`**：v1 已产出带源码的 `.hob`；下一步是把源码换成序列化的
  `Unit`（[vm-migration.md](./vm-migration.md) R3），版本字段已预留；
- **应用清单**（`App { }`）：如果真需要应用级配置（标题、默认页、权限、部署目标），
  那是新的顶层对象，而不是把文件列表写进语言；
- **`--watch`**：开发时监听目录变化，重新编译——纯工具行为。

## 10. 相关文档

- [design.md](./design.md) §1：文档层与运行时的边界
- [data-model.md](./data-model.md) §7：声明合并与跨容器重名
- [flow.md](./flow.md) §4.4：`Function` 的命名
- [expressions.md](./expressions.md) §5.6：点分调用
- [spec-status.md](./spec-status.md)：哪些已经定义
