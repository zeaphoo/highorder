# 数据对象：读、写、原子

本文定义**数据怎么进来、怎么改、怎么一起成功或一起失败**。语言没有语句层
（[design.md](./design.md) §2），所以这三件事都必须由**对象**表达。

> 状态：**部分实现**：`Load`/`Save`/`Update`、`CreateObject`/`UpdateObject`/
> `DeleteObject` 已在 `Memory` 上落地；`Transaction` 已支持全局快照/回滚、两种步骤
> 写法、步骤白名单、`into: { results }`，并禁止步骤自带 `when`/`on_error`/`into`。
>
> 这些命令操作的东西（表、行、`_id`、版本、权限）定义在
> [data-model.md](./data-model.md)。
>
> 相关：[builtin-objects.md](./builtin-objects.md) §5 命令对象、
> [query-objects.md](./query-objects.md) `Query`/`Foreach`、
> [net-objects.md](./net-objects.md) `Fetch`。

## 1. 三个动词，一个绑定

| 动词 | 对象 | 返回 | 现状 |
|---|---|---|---|
| 读 | `Query`（表）、`Load`（单值槽）、`Fetch`（网络）、`LocalValue`（`locals`） | 数据 | `Fetch` ✅，其余 ❌ |
| 写 | `CreateObject` / `UpdateObject` / `DeleteObject`（表）、`Save` / `Update`（单值槽） | 写后的值 | ❌ |
| 原子 | `Transaction`（命令，body 是**步骤清单**） | 每步结果的列表 | ❌ |

**绑定只有一个**：`into:`（[design.md](./design.md) §2.1）。三个动词的结果都靠它
落到 `locals`，没有第二种"赋值"。

```hola
Query  { from: "object.todo" filter: {{ it.done == false }} into: "todos" }
Fetch  { into: "data" sources: [...] }
Transaction {
    UpdateObject { name: "object.item" object_id: {{ locals.item_id }} value: { stock: {{ locals.stock - 1 }} } }
    CreateObject { name: "object.order" value: { item_id: {{ locals.item_id }} } }
    into: "outcome"
}
```

`Transaction` 的步骤也可以写成 `steps:` 列表，两种写法等价（§4.2）。

## 2. 读

### 2.1 `Query`：从存储读

```hola
Query {
    from: "object.todo"
    filter: {{ it.done == false }}
    order_by: "-_created"
    limit: 30
    into: "todos"
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `from` | ✅ | 地址：`object.<name>` / `session.<name>` / `memory.<name>`（[data-model.md](./data-model.md) §1） |
| `filter` | | `{{ }}` 表达式，`it` 是当前行；字符串形态是编译期错误 |
| `order_by` | | 字段名，`-` 前缀倒序；保留键写 `_created` |
| `limit` / `offset` / `total_into` | | 分页与总数 |
| `into` | ✅ 命令位置 | 结果列表绑定到 `locals.<name>` |

唯一例外：`Migration.pending` 里的 `Query` 不带 `into:` —— 行由平台供给
（[migration.md](./migration.md) §3）。

过滤的条件、可下推子集、排序与分页的语义见 [query.md](./query.md)。

**同一个对象有两种位置**，语义不同：

- 命令位置（`Action` 的步骤、命令列表、`Transaction` 的步骤里）：**执行**，必须给 `into:`；
- `model:` 位置（`Foreach.model`、表格的 `model`）：只是**描述**，由使用它的
  对象去执行。

缺 `into:` 的执行位置是编译期错误（`Query.into is required in a command`）。

### 2.2 `LocalValue`：从 `locals` 读

```hola
LocalValue { field: "it.tags" }
```

用于把 `locals` 的一部分作为值传给另一个对象，避免在 `{{ }}` 里写长表达式。
它不产生"新数据"，只是一个引用。

### 2.3 `Fetch`：从网络读

见 [net-objects.md](./net-objects.md)。要点：一个命令、N 个请求、**一次等待**，
每源一个 `{ status, body }` 或 `{ error }`，一个源失败不影响其他源。

## 3. 写

### 3.1 三个对象

| 对象 | 属性 | 说明 |
|---|---|---|
| `CreateObject` | `name`（`object.<类型>`）、`value` | 新建一行，返回新建的对象（含生成的 `_id`） |
| `UpdateObject` | `name`、`object_id`、`value`、`unset`、`if_version` | 改一行，返回改后的对象 |
| `DeleteObject` | `name`、`object_id`、`confirm`、`if_version` | 删一行，返回 `null` |

### 3.2 写语义：`patch`（合并，不是整体替换）

`value` 是一个**增量**，不是整行。合并规则只有一份
（`hola_bytecode::convert::patch`，将来与 `into:` 共用）：

| `value` 里的东西 | 结果 |
|---|---|
| 普通键 | **深层合并**进旧值 |
| 数字 / 字符串 / 布尔 | 替换旧值 |
| `null` | 把该键置为 `null`（**不是删键**） |
| 列表 | **整体替换**（没有元素身份，不做按元素合并） |
| 旧值不是对象 | 直接替换成新值 |

删键靠显式声明，因为"设成 `null` 就是删掉"是歧义的重灾区（`null` 本身是合法值）。
两个动作、两种写法：

| 想要 | 写法 |
|---|---|
| 这个键还在，值是 `null` | `value: { note: null }` |
| 这个键不存在了 | `unset: ["note"]` |

`unset` 是**命令自己的属性**，不是 `value` 里的特殊键——要删的东西不是值，是动作；
放进 `value` 就得造一个 `$delete` 之类的魔法键名，而 `$` 不是合法的属性名
（[language-spec.md](./language-spec.md) §7）。

```hola
UpdateObject {
    name: "object.todo"
    object_id: {{ it._id }}
    value: { assignee: {{ it.owner }} }
    unset: ["owner"]
}
```

| `unset` 规则 | |
|---|---|
| 语法 | 字符串列表，点分路径逐层进入：`["owner", "profile.nickname"]` |
| 键不存在 | 静默无操作（幂等——迁移重跑靠它） |
| 与 `value` 同一个键 | **编译期错误**：不能既写又删 |
| `CreateObject` 带 `unset` | **编译期错误**：新行没有可删的键 |
| 保留键 | **编译期错误**：`_id` / `_version` / 时间戳不能删 |
| 数据键里含 `.` | 无法表达（点分路径会拆开）——不支持单独删，见 [data-model.md](./data-model.md) §4.4 |

`unset` 不受 `Shape` 约束：声明字段、未声明字段都能删。删除本身是写操作，
所以照样要过 `if_version`。

### 3.2.1 未声明的键

`value` 里出现当前 `Shape` / `Schema` 没声明的键时，分三种：

| 情况 | 结果 |
|---|---|
| `CreateObject` | **错误**（带最近似建议） |
| 更新，且这一行里本来就有该键 | **允许** |
| 更新，且这一行里没有该键 | **错误** |

理由与完整规则见 [data-model.md](./data-model.md) §4.4。一句话：新数据必须合契约，
老数据不被强改。这条规则让"读整行 → 改一个字段 → 写回"不会因为多带了几个老字段
而失败。

### 3.3 目标寻址

| 目标 | 写法 | 状态 |
|---|---|---|
| `locals` 顶层键 | `into: "name"` | ✅ 已实现 |
| `locals` 路径 | `into: "form.done"`、`into: "items[0].done"` | ❌ 待实现，走同一个 `patch` |
| 存储里的一行 | `name` + `object_id` | ❌ |

路径写法在编译期能确定目标，所以它可以走"就地 patch"；`object_id` 是运行期
值（来自 `locals`/`it`），所以它必须经过宿主。

### 3.4 失败与返回

- `object_id` 不存在 → **错误**（不是 `null`）：写错目标不该被静默当成功；
- 版本不符（`if_version`）→ **冲突错误**；
- 成功 → 返回**写后的值**，这样 `into:` 能接住（`CreateObject` 的 `_id` 就靠它）。

### 3.5 可见性

| 谁 | 什么时候看得见 |
|---|---|
| 同一 `Program` 的后续命令/表达式 | 存储读：**立刻**（写入后下一次 `Query` 就能读到）；`locals`：立刻 |
| `into:` 的绑定 | 命令结束（`Await` 之后）立刻 |
| 其他请求 | 由宿主事务边界决定（见 §4） |

不存在"值被缓存住"的情况：`Query` 每次都真的去读。

## 4. 原子：`Transaction`

### 4.1 要解决的问题

几件事必须一起成功或一起不生效：

```hola
// 想表达：扣一件库存 + 建一条订单，要么都成，要么都不成
Transaction {
    UpdateObject { name: "object.item" object_id: {{ locals.item_id }} value: { stock: {{ locals.stock - 1 }} } }
    CreateObject { name: "object.order" value: { item_id: {{ locals.item_id }} } }

    into: "outcome"
}
```

### 4.2 形状：一个命令，body 是**步骤清单**

`Transaction` 是**一个命令对象**（一个 `Call`），不是容器。步骤写在**子对象**里——
语言只有一条通用规则：对象的 child 是它的主体。`Transaction` 不是例外。

`steps:` 列表是**等价写法**，两种写法编译成同一个值：

| 写法 | 状态 |
|---|---|
| 子对象（推荐） | ✅ |
| `steps: [ … ]` | ✅ 等价，保留兼容 |
| 两者同时出现 | **编译期错误**（只能选一种） |

书写顺序仍按三段式（[language-spec.md](./language-spec.md) §4.1）：`idempotency_key` 在
前，步骤居中，`into` 在后。位置不影响求值时机。

**为什么子对象可以是数据。** child 编成什么，由**父 block** 决定（与
[service.md](./service.md) §4 是同一条规则）：

| 父 block | child 编译成 |
|---|---|
| `Program` / `Action` / `Branch` / `Each` | 一条命令 → 一个 `Call` |
| `Transaction` | 一份数据 → `{ 对象名, 属性 }`，进步骤清单，**不 emit `Call`** |

所以 `Transaction` 的 child 是"写在命令位置上的数据"：语法统一，产出的是清单而不是
调用。宿主拿到的仍是**已经求值好的数据**，不是脚本。

**求值时机：整份清单在进入事务之前一次性算完**，之后不再求值。这一点与写法无关，
是形状决定的。由此有三条边界：

- ✅ 步骤里的 `{{ }}` 会先被求值（`object_id: {{ locals.item_id }}` 可用）；
- ❌ **步骤之间不能传结果**：后一条步骤拿不到前一条返回的对象。这是**定死的**，
  不是待补的缺口；需要"建了再用"，用兄弟命令序列（§4.6）；
- ❌ 步骤上不能带 `when` / `on_error` / `into:`：它们都要求"运行到这一步时求值"或
  "接住这一步的结果"，与"进入前算完"冲突（[flow.md](./flow.md) §2.2、
  [failure.md](./failure.md) §7）。

### 4.3 语义（要求实现遵守的）

| 方面 | 要求 |
|---|---|
| 原子性 | 全部步骤成功才算成功；任一步失败，**所有步骤都不生效** |
| 可见性 | 对事务外**不可见**，直到提交；提交后一次性可见 |
| 事务内读己之写 | 允许（步骤按顺序应用） |
| 隔离 | 至少"写冲突可检测"；目标是 serializable。由宿主/store 实现 |
| 求值时机 | 整份步骤清单在**进入事务之前**一次性求值，之后不再求值（§4.2） |
| 取消 | 只在**进入事务之前**有效。进入之后没有取消点：事务由自己的原子边界收尾（提交或整体回滚），不会停在中间 |
| 超时 | 由宿主的事务边界决定：整体提交或整体回滚，不会停在中间 |
| 嵌套 | **不允许**，`Transaction` 里出现 `Transaction` 是错误 |
| 失败报告 | 错误里带失败步骤的**序号与对象名**（`Transaction step 2 (CreateObject): …`） |
| 返回值 | 提交后返回 `{ results: [每步结果] }`，`into:` 绑它 |

事务没有"进行到一半"这个状态可以被打断：宿主从头到尾持有原子边界，接受的是整份
清单。所以取消不是事务内部的机制——内部本来就没有 VM 的检查点（§4.7）。

失败报告里的步骤序号按**声明顺序**数（不是按实际执行的次数），这样用户能直接在
源码里定位到那一行。

### 4.4 步骤里只允许数据对象

事务的步骤里只允许**数据**操作（`Query` / `CreateObject` / `UpdateObject` /
`DeleteObject` / `LocalValue`），子对象和 `steps:` 两种写法检查同一份白名单。出现
外部能力一律报错：

```
error: a transaction may only contain data operations; `Fetch` cannot be rolled back
```

理由：网络调用、控制台输出、打开模态框都**回滚不了**。把它们包进事务只会造出
"承诺原子但做不到"的假象。需要"先把数据取回来再写"时，把 `Fetch` 放在事务
**外面**，用 `into:` 落到 `locals`，再把值传进事务（§4.2 的表达式求值正好支持）。

### 4.5 重试与幂等

网络/超时会让调用方重试，重试**不能**重复建单：

| 属性 | 说明 |
|---|---|
| `idempotency_key` | 可选字符串。同一个键只提交一次；结果对象保存在 Store 的保留表 `_ho_idempotency`，重试直接返回第一次的 `{ results }`。键在每次执行之间持久化，不做时间窗口淘汰 |
| `if_version`（在步骤里） | 乐观并发：版本不符即冲突失败 |

没有幂等键时，重试**可能**重复生效 —— 文档要求实现方在事务失败时明确记录
"未提交"，而不是"可能提交了"。

### 4.6 与普通命令序列的区别

语言里没有"命令块"这种东西：**兄弟顺序**（`Program`/`Action` 的子对象）和
**命令列表**（`click: [A, B]`）就是顺序执行，没有原子性。

| | 兄弟 / 列表 | `Transaction` |
|---|---|---|
| 是什么 | 若干个独立命令 | **一个命令**，body 是**已求值的步骤清单** |
| child 编成什么 | 每条 child 一个 `Call` | 清单里的一项数据，不 emit `Call` |
| 谁来执行 | 每条命令走自己的 handler | 宿主，在自己的原子边界内 |
| 失败语义 | 前面的步骤已经生效 | 全部不生效 |
| 步骤间传值 | 可以（`into:` + 后续表达式） | 不行（清单提前求值） |
| 用途 | 普通命令序列 | 必须一起成功的数据变更 |

两者不能互相替代：要"每步都能用上一步的结果"，用兄弟顺序；要"全部或没有"，
用 `Transaction`。同时需要两者时，把一个 `Transaction` 当作序列里的一步。

### 4.7 为什么不做成"VM 事务块"

子对象写法容易让人以为"VM 在跑命令体，只是把结果攒起来"。不是：父 block 是
`Transaction` 时 child 编成数据、不 emit `Call`（§4.2），所以子对象**不改变执行模型**，
只改变写法。

另一条路线是让 VM 真的执行 body，宿主提供 `begin`/`commit`/`rollback` 钩子（失败时
VM 回卷帧并通知宿主回滚）。它能支持步骤间传值与逐步 `into:`，但要求：

- VM 的 `Call` 需要成对的 begin/end 语义，错误路径要保证 rollback 被调用；
- 宿主需要在**跨命令**期间持有事务状态，与"一个命令一个 handler 调用"的现有
  约定冲突（[vm-architecture.md](./vm-architecture.md) §2.5）；
- cancel/panic 路径都要接入回滚，否则"原子"只是口号。

代价明显更高，而换来的"步骤间传值"有兄弟命令序列这个替代（§4.6）。所以当前定为：
**事务是宿主的责任，body 是一份已求值的清单**。

### 4.8 待定

**已定，不是待定**：步骤之间不传值，也不引入任何"引用上一步结果"的写法（不需要
`Ref`）。这是形状的直接结果（§4.2），不是遗漏。需要"上一步的返回值"时用兄弟命令
序列（§4.6）；需要"全部或没有"时接受清单提前求值。

还剩两条：

- **事务的隔离级别**：文档要求"写冲突可检测"，但 serializable 需要 store 支持
  版本号；与 [net-objects.md](./net-objects.md) 里缓存/ETag 的待议项是同一件事。
- **多 store 的事务**：目前假定一个事务只碰一个 store。

## 5. 未定与顺序

建议的实现顺序（每条都能独立验证）：

1. `patch(old, new)` 纯函数 + 单测（合并规则，无宿主）；
1.5 `unset(old, paths)` 纯函数——`patch` 的逆操作，同样无依赖；
2. `into:` 支持路径 → 局部属性更新可用（`locals.form.done`）；
3. `Query` 作为命令 + `into:`（只读，无原子性要求）；
4. `CreateObject`/`UpdateObject`/`DeleteObject`（需要数据模型：store、`_id`、版本）；
5. `Transaction`（需要 4 与宿主的原子边界）。

1–2 不依赖任何数据模型，可以先做；3–5 需要先定"存储是什么"（谁来存、`_id` 怎么
生成、版本从哪来）。
