# 数据对象：读、写、原子

本文定义**数据怎么进来、怎么改、怎么一起成功或一起失败**。语言没有语句层
（[design.md](./design.md) §2），所以这三件事都必须由**对象**表达。

> 状态：**全部是规范草案**。已实现的只有 `Fetch`（网络读）和 `into:`（绑定）。
> `Query` 作为命令、`CreateObject`/`UpdateObject`/`DeleteObject`、`Transaction`
> 都没有实现。本文先把语义定死，实现逐条跟上。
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
| 原子 | `Transaction`（容器） | 每步结果的列表 | ❌ |

**绑定只有一个**：`into:`（[design.md](./design.md) §2.1）。三个动词的结果都靠它
落到 `locals`，没有第二种"赋值"。

```hola
Query  { from: "object.todo" filter: {{ it.done == false }} into: "todos" }
Fetch  { into: "data" sources: [...] }
Transaction { into: "outcome" steps: [...] }
```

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
| `UpdateObject` | `name`、`object_id`、`value`、`if_version` | 改一行，返回改后的对象 |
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

删键需要显式的 `DeleteObject`（或将来的 `$delete` 标记）；没有"设成 null 就是
删掉"这种歧义。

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
    into: "outcome"
    steps: [
        UpdateObject { name: "object.item" object_id: {{ locals.item_id }} value: { stock: {{ locals.stock - 1 }} } }
        CreateObject { name: "object.order" value: { item_id: {{ locals.item_id }} } }
    ]
}
```

### 4.2 形状：一个命令，body 是**数据**

`Transaction` 是**一个命令对象**（一个 `Call`），`steps:` 是一个**步骤列表**——注意它是
**数据**（值的列表），不是命令体：别的容器用子对象表达命令序列，`Transaction` 不行，
因为它的 body 在调用前就求值完了（§4.2）。
和 `Fetch.sources` 同构：宿主拿到的是**已经求值好的数据**，不是脚本。

这一点决定了它的能力边界，必须写清楚：

- ✅ 步骤里的 `{{ }}` 会先被求值（`object_id: {{ locals.item_id }}` 可用）；
- ❌ **步骤之间不能传结果**：`steps[1]` 拿不到 `steps[0]` 返回的对象，因为整个
  body 在调用前就求值完了。要"建了再用"，见 §4.8。

### 4.3 语义（要求实现遵守的）

| 方面 | 要求 |
|---|---|
| 原子性 | 全部步骤成功才算成功；任一步失败，**所有步骤都不生效** |
| 可见性 | 对事务外**不可见**，直到提交；提交后一次性可见 |
| 事务内读己之写 | 允许（步骤按顺序应用） |
| 隔离 | 至少"写冲突可检测"；目标是 serializable。由宿主/store 实现 |
| 取消 | VM 取消（`CancelFlag`）→ **不提交**（视为失败） |
| 超时 | 同上：不提交 |
| 嵌套 | **不允许**，`Transaction` 里出现 `Transaction` 是错误 |
| 失败报告 | 错误里带失败步骤的**序号与对象名**（`Transaction step 2 (CreateObject): …`） |
| 返回值 | 提交后返回 `{ results: [每步结果] }`，`into:` 绑它 |

### 4.4 body 里只允许数据对象

事务里只允许**数据**操作（`Query` / `CreateObject` / `UpdateObject` /
`DeleteObject` / `LocalValue`）。出现外部能力一律报错：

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
| `idempotency_key` | 可选字符串。宿主在窗口期内对同一个键只提交一次，重复请求返回第一次的结果 |
| `if_version`（在步骤里） | 乐观并发：版本不符即冲突失败 |

没有幂等键时，重试**可能**重复生效 —— 文档要求实现方在事务失败/取消时明确记录
"未提交"，而不是"可能提交了"。

### 4.6 与普通命令序列的区别

语言里没有"命令块"这种东西：**兄弟顺序**（`Program`/`Action` 的子对象）和
**命令列表**（`click: [A, B]`）就是顺序执行，没有原子性。

| | 兄弟 / 列表 | `Transaction` |
|---|---|---|
| 是什么 | 若干个独立命令 | **一个命令**，body 是数据 |
| 谁来执行 | 每条命令走自己的 handler | 宿主，在自己的原子边界内 |
| 失败语义 | 前面的步骤已经生效 | 全部不生效 |
| 步骤间传值 | 可以（`into:` + 后续表达式） | 不行（body 提前求值） |
| 用途 | 普通命令序列 | 必须一起成功的数据变更 |

两者不能互相替代：要"每步都能用上一步的结果"，用兄弟顺序；要"全部或没有"，
用 `Transaction`。同时需要两者时，把一个 `Transaction` 当作序列里的一步。

### 4.7 为什么不做成"VM 事务块"

另一条可行路线是让 VM 执行 body，并在宿主侧提供 `begin`/`commit`/`rollback`
钩子（失败时 VM 回卷帧并通知宿主回滚）。它能支持步骤间传值与 `into:`，但要求：

- VM 的 `Call` 需要成对的 begin/end 语义，错误路径要保证 rollback 被调用；
- 宿主需要在**跨命令**期间持有事务状态，与"一个命令一个 handler 调用"的现有
  约定冲突（`docs/hola/vm-architecture.md` §2.5）；
- 取消/panic 路径都要接入回滚，否则"原子"只是口号。

代价明显更高，所以当前定为：**事务是宿主的责任，形如 `Fetch`**（§4.2）。

### 4.8 待定

- **步骤间引用上一步的结果**：需要一种引用写法（例如 `Ref { step: 0 field: "_id" }`），
  目前没有。这是 `Transaction` 能用的最大限制。
- **事务的隔离级别**：文档要求"写冲突可检测"，但 serializable 需要 store 支持
  版本号；与 `net-objects.md` 里缓存/ETag 的待议项是同一件事。
- **多 store 的事务**：目前假定一个事务只碰一个 store。

## 5. 未定与顺序

建议的实现顺序（每条都能独立验证）：

1. `patch(old, new)` 纯函数 + 单测（合并规则，无宿主）；
2. `into:` 支持路径 → 局部属性更新可用（`locals.form.done`）；
3. `Query` 作为命令 + `into:`（只读，无原子性要求）；
4. `CreateObject`/`UpdateObject`/`DeleteObject`（需要数据模型：store、`_id`、版本）；
5. `Transaction`（需要 4 与宿主的原子边界）。

1–2 不依赖任何数据模型，可以先做；3–5 需要先定"存储是什么"（谁来存、`_id` 怎么
生成、版本从哪来）。
