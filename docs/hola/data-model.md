# 数据模型：值、表与三个容器

本文定义**数据长什么形状、放在哪、怎么读写**。上层的读写命令
（`Query` / `CreateObject` / `UpdateObject` / `DeleteObject` / `Transaction`，
[data-objects.md](./data-objects.md)）只描述参数；没有这一层，它们无法描述行为。

> 状态：**已实现**。`Memory`/`Session`/`Store`、`Shape`/`Schema`、CRUD/Query/
> Aggregate/Transaction、`_id`/`_version`、写入校验、读侧合成、迁移、
> `Transaction.idempotency_key`、`Schema.index` 引用检查均已落地。
> Store 后端：内存、JSON（原子替换）、SQLite（WAL + 事务 + `integrity_check`
> 备份/恢复）；`--store *.sqlite/.db` 自动选 SQLite。一个 Store 文件在进程启动时加
> `.lock` 排它锁，第二个进程直接报错退出。Session 表可持久化（`--session-store`，
> 扩展名 `.sqlite/.db` 选 SQLite，否则 JSON），外部后端实现同一 trait。多块同名声明会合并（字段相同则去重，冲突则编译期错误）。
> `date`/`datetime` 在 JSON 里写成 `{ "$date": … }` / `{ "$datetime": … }`，快照读回时恢复类型。

## 1. 一张表看完

数据模型由两个定义对象和三个容器组成，两个维度正交：

|  | 装**一个值** | 装**多行** |
|---|---|---|
| **定义** | `Shape` | `Schema`（= `Shape` + 身份 + 唯一性） |
| **放在 `Memory`**（一次执行） | 本次执行内有效 | 每行有 `_id` |
| **放在 `Session`**（一个会话，跨请求） | 会话内有效，带 `_version` | 每行有 `_id`、`_version` |
| **放在 `Store`**（持久） | 带 `_version` / 时间戳 | 每行有 `_id`、`_version` / 时间戳 |
| **动词** | `Load` / `Save` / `Update` | `Query` / `CreateObject` / `UpdateObject` / `DeleteObject` |

两条判断线，互相独立：

- **粒度**决定用 `Shape` 还是 `Schema`，也决定动词：*"我要的是这个名字下的一个值，
  还是一堆能按 id 找的行？"*
- **容器**决定寿命与可见范围：`Memory` 是这次执行，`Session` 是这次会话，
  `Store` 是所有人（[session.md](./session.md) §1）。

所以六种组合都合法：`{ Memory | Session | Store } { Shape | Schema }`。

地址靠前缀区分，三个前缀对三个容器：

| 地址 | 指向 |
|---|---|
| `object.todo` | `Store` 里的 `Schema`（表），也用于 `Query.from` |
| `object.config` | `Store` 里的 `Shape`（单值） |
| `session.wizard` | `Session` 里的 `Shape`（单值） |
| `session.draft_line` | `Session` 里的 `Schema`（表） |
| `memory.prefs` | `Memory` 里的 `Shape`（单值） |
| `memory.draft` | `Memory` 里的 `Schema`（表） |

`locals` 不在这张表里：它是**对象作用域**的局部值，不是数据模型的一部分，
见 §5.2。`user` 也不在：它是**宿主注入的只读上下文**，不是容器
（[session.md](./session.md) §3）。

## 2. 共用词汇：`Property`、`data_type`、`Enum`

`Shape` 和 `Schema` 都用同一种子对象描述字段。这不是两套类型系统，
只有一份定义、一份校验。

```hola
Property { name: "title" data_type: "string" required: true }
```

| 属性 | 说明 |
|---|---|
| `name` | 字段名 |
| `data_type` | 类型：类型名或类型表达式，见下 |
| `required` | 是否必填（创建时必须给值，或由 `default` 填） |
| `default` | 默认值，只在创建时用 |
| `unique` | 单字段唯一（表内的 `unique_keys` 是组合唯一，两者可并存） |
| `min_length` / `max_length` | 字符串长度（按**字符**） |
| `min` / `max` | 数值范围、`list` 的元素个数 |
| `format` | 命名格式：`email` / `url` / `uuid` / `ipv4` / `date` / `time` / `datetime`。**封闭清单**，写错是编译期错误 |
| `pattern` | 正则，**整体匹配**；引擎约束与语法子集见 [values.md](./values.md) §7 |
| `validate` | 一个 `Function` 名，返回真/假；逃生舱 |

**这些是数据约束，不是用户交互。** 违反它们说明写进来的数据不符合规范：
`Save` / `Update` / `CreateObject` / `UpdateObject` **命令失败**，值不写入
（§6.1）。要"把错误显示给用户"，那是 `Validate` 的事
（[builtin-objects.md](./builtin-objects.md) §5.3）——同一个谓词、两种响应：

| | `Property` 上的约束 | `Validate` 里的规则 |
|---|---|---|
| 属于 | 数据模型（`Shape` / `Schema`） | 交互（表单） |
| 违反时 | 命令失败，不写入 | 返回**错误码**给 UI |
| 词表 | `required` / `min_length` / `format` / `pattern` / `validate` | 同一份，外加跨字段规则 |

谓词的实现在一处（[values.md](./values.md)），声明在两处，响应各归各的。

这些约束不是存储专属：内存容器同样要检查。

### 2.1 `data_type` 接受两种形式

| 形式 | 写法 | 含义 |
|---|---|---|
| 类型名 | `data_type: "string"` | 值类型，或者是某个已声明的 `Shape.name` |
| 类型表达式 | `data_type: Enum { … }`、`data_type: Shape { … }` | 由对象表达的约束 |

**能作为类型名的值类型**（就是能存进容器、能出现在行里的那些）：

```text
bool  int  float  string  list  object  date  datetime
```

`date` / `datetime` 的存储形态是**字符串**（[types.md](./types.md) §9.5），
所以它们在 JSON 里不带来新形状，只带来一条校验。

- 不含 `null`：字段"可以没有值"用 `required: false` 表达；
- 不含 VM 内部类型（`char` / `uint` / `tuple` / `range` / `function` / `iterator`，
  [types.md](./types.md) §8）；
- 写一个不认识的名字是**编译期错误**，不是运行时才发现空约束。

**已知名字表 = 上面这 6 个 + 所有已声明的 `Shape.name`。** 声明顺序无关：
`Shape` 在文件后面声明，前面照样能引用（见 §7.1）。拼错的 `Shape` 名和拼错的
值类型名是同一种错误。

`data_type: Shape { … }` 是**匿名**内联形状：它没有名字，所以不能被别的字段复用、
也不能 `Load`。需要复用时单独声明一个 `Shape`。

不做隐式转换：`"1"` 写进 `int` 字段是错误，要显式 `as`。类型约束是检查，不是转换器。

### 2.2 旧类型名

| 旧写法 | 现在的写法 |
|---|---|
| `text` | `string` |
| `number` | `int` 或 `float` |
| `color` | `string`（颜色字面量就是字符串） |
| `user_id` | `string` + `lookup` 表达关系 |
| `datetime` | **不可用**：语言没有日期类型（[types.md](./types.md) §9） |
| `list[string]` | `list`（不做元素参数化；需要约束就用 `Enum` 或校验） |

### 2.3 `Enum`：值是固定清单里的一个字符串

```hola
Property {
    name: "priority"
    data_type: Enum {
        values: ["low", "normal", "high"]
        default: "normal"
    }
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `values`（`enum` 同义） | ✅ | 非空、去重、**只能是字符串**的清单 |
| `default` | | 可省略；给了就必须是 `values` 里的一个 |

语义（四件事都定死，免得各实现一套）：

| 方面 | 规定 |
|---|---|
| 存储形态 | 就是那个字符串，不存下标、不存符号 |
| 写入校验 | 不在清单里 → 错误：`"urgent" is not one of low, normal, high` |
| `default` | 只在创建时填；`default` 不在清单里是**编译期**错误 |
| `null` | 字段 `required: false` 时可以没有值（`null`）；`null` 不是清单成员 |
| 相等/比较 | 按字符串（[types.md](./types.md) §4） |
| `is` | 值仍是 `string`：`{{ row.priority is string }}` 为真 —— `Enum` 是**模式层**的约束，不是新值类型 |
| `patch` | 与字符串字段一致；`null` 置空（[data-objects.md](./data-objects.md) §3.2） |
| 演进 | 加值是安全的，不动数据；删值后老行里会留下"不在清单里的值"，靠迁移清理（§4.4、[migration.md](./migration.md)） |

`values` 的顺序**没有语义**（不参与比较、不排序），只是给人看和给 UI 列选项用。

### 2.4 约束管写入，不管读取

§2 这些约束是**写入契约**，不是读取投影：

| 时机 | 校验范围 |
|---|---|
| 创建一行 | 所有声明字段（`required` + `data_type` + 各项约束） |
| 更新一行 | **只看 `value` / `unset` 提到的键** |
| 读取 | 什么都不查 |

所以读出来的值**可能不符合当前 `Shape`**——那不是 bug，是还没迁移的老数据。
两条后果：

- **读返回完整文档**：行里有什么键就返回什么键，包括当前 `Shape` 没声明的；
- **缺的键按 `default` 合成**，没有 `default` 得 `null`。合成只发生在返回值里，
  不写回存储（要写回得显式做，见 §4.4）。

这是 [migration.md](./migration.md) 里"零迁移"那一半的地基：加字段不需要动任何数据。

## 3. `Shape`：一个值的结构

```hola
Shape {
    name: "address"
    Property { name: "city" data_type: "string" }
    Property { name: "zip"  data_type: "string" required: true }
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `name` | ✅ | 值名；地址是 `memory.<name>` 或 `object.<name>` |
| `Property` 子对象 | ✅ | 字段清单，见 §2 |

`Shape` **只有字段**：字段里没有 `_id`、没有 `unique_keys`。容器可能另有自己的元数据
（`Store` 的 `_version`，见 §5.3），但那是容器维护的，不写进 `Shape`。

字段名不能是容器的保留键（`_id` / `_version` / `_created` / `_updated`）：这些名字留给
容器元数据，声明成字段是**编译期错误**。

一个 `Shape` 可以出现在两个地方，语义相同：

| 用在哪 | 例子 | 含义 |
|---|---|---|
| 容器里的单值槽 | `Memory { Shape { name: "prefs" … } }` | 这个地址下装**一个**值 |
| 别的字段的类型 | `Property { name: "addr" data_type: "address" }` | 嵌套形状 |

### 3.1 值从哪来

单值槽没有"创建/删除"，只有读和写：

| 情况 | `Load` 的结果 |
|---|---|
| 这个地址从没写过 | 按 `Property.default` 合成的值；没有 `default` 的字段是 `null` |
| 写过 | 上次写入的值 |

`required` 在**写入**时检查，不在 `Load` 时检查：一个刚出生、从没写过的槽可以是
"字段全 `null`"的状态，因为它的值由 `default` 决定，不由 `required` 决定。
否则一个"必填但还没填"的表单槽就没法存在了。

## 4. `Schema`：一张表

```hola
Schema {
    name: "todo"
    unique_keys: ["title"]
    Property { name: "title" data_type: "string" required: true }
    Property { name: "done"  data_type: "bool"   default: false }
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `name` | ✅ | 表名；地址是 `memory.<name>` 或 `object.<name>` |
| `unique_keys` | | 组合唯一键；冲突写入是**错误**，不是覆盖 |
| `Property` 子对象 | ✅ | 字段清单，见 §2 |

`Schema` = `Shape` + **身份** + **唯一性**。就这两条，没有第三条。

### 4.1 行的形状

一行是**普通对象**（[types.md](./types.md) 里的 `object`），加上保留键：

| 键 | 类型 | 在 `Memory` | 在 `Store` |
|---|---|---|---|
| `_id` | `string` | ✅ 容器分配 | ✅ store 分配 |
| `_version` | `int` | ❌ 不存在 | ✅ 每次成功写入加一 |
| `_created` / `_updated` | `string` | ❌ 不存在 | ✅ ISO 时间戳，store 维护 |

**`_id` 是身份，不是存储的副产品。** 内存里的行同样需要它：想在 `Foreach` 里给每一
行挂一个 `UpdateObject`、想在列表里做稳定 key、想在写回 `Store` 时对上号，都靠它。
所以 `_id` 属于 `Schema`（表），`_version` / 时间戳属于 `Store`（耐久性）。

**读一行返回的是完整文档**：行里有什么键就返回什么键，包括当前 `Schema` 没声明的
（§4.4）。声明了但文档里没有的键，按 `default` 合成，没有 `default` 得 `null`；
合成只发生在返回值里，不写回存储。

`_id` 由容器分配，客户端不指定：

- `Memory`：执行内计数器，保证**本次执行内**唯一；字符串形式由实现决定，不保证可解析；
- `Store`：store 分配，单调或随机，只要唯一。

保留键在**读写里都可见但不可写**：`value` 里出现保留键是错误（不是"试试看"）。
这样"用 patch 改 id"这种破坏不会发生。

### 4.2 唯一键

`unique_keys` 里的字段组合在**表内**唯一，内存表和存储表都一样。冲突写入是错误
（`a todo with this title already exists`），不是"覆盖"。

当前内存实现把冲突报成 `validation`，`details` 为 `{ field, code: "unique" }`；
值为 `null` 的键不参与唯一性比较（与 SQL 的 `UNIQUE` 一致）。

### 4.3 必填与默认值

- **创建时**：`required: true` 的字段必须有值（或由 `default` 填），所有声明字段都校验；
- **更新时**：只校验 `value` / `unset` 提到的键。没提到的字段既不动、也不查——
  所以给一张老表加一个 `required` 字段，不会让老行立刻失效；
- `default` 用在两处：创建时填缺失字段，读取时合成缺失的键（§2.4）。

### 4.4 行的演进：`Shape` 改了，老行怎么办

`Shape` 是**写入契约**。改了它，存储里的老行不会自动变，也不需要变——只要读得出来、
写的时候不出错。本节把"读什么、写什么会怎样"定死；完整的演进策略见
[migration.md](./migration.md)。

行里相对当前 `Shape` 有两类键：

| 键 | 从哪来 | 读 | 写 |
|---|---|---|---|
| 声明了、文档里没有 | 新增字段 | 按 `default` 合成，没有则 `null` | 正常写 |
| 文档里有、没声明 | 删掉的字段、旧版本写的、外部系统写的 | **原样返回** | 见下表 |

写的时候的四条规则：

| 操作 | 规则 |
|---|---|
| `CreateObject` 带未声明键 | **错误**：`unknown field "legacy" in todo`。新数据必须合契约 |
| 更新时写**行里已有**的未声明键 | **允许**——读-改-写、分批清理、与外部系统共存都靠这条 |
| 更新时写**行里没有**的未声明键 | **错误**——挡住 typo（`ownr` 不会静默建一个新字段） |
| `unset` 删任意键（声明与否） | **允许** |

一句话：**合并后的未知键集合 ⊆ 合并前的未知键集合**。`patch` 本来就要先读旧行，
这条对实现是免费的。

"行里有没有"看的是**文档里的实际键**，不是合成出来的默认值：`priority` 被合成为
`2`，但文档里并没有这个键——写 `priority` 当然允许（它已声明），而写一个从未
存在过的未声明键仍然报错。

#### 休眠字段

删掉一个 `Shape` 字段，**数据不动**。它变成休眠字段：读得到、写得进（规则同上）、
把字段加回 `Shape` 值就回来了。

所以删字段是可回退的，"回滚 `Schema`"等于"回滚数据"——只要没人跑过 `unset`。

#### 不做 `_schema_version`

行上不挂模式版本号。

| | |
|---|---|
| 代价 | 每次读都要按版本分派，读路径变复杂；版本字段要跟着每次模式变更维护 |
| 收益 | 只是把"读时升级"藏起来——遇到重命名、类型变更，照样要写转换代码 |
| 结论 | 迁移是**一次性的显式动作**（[migration.md](./migration.md)），不是每次读的副作用 |

#### 必须真跑迁移的变更

读侧合成 + `unset` 覆盖不了的，只有这几种：

| 变更 | 为什么必须动数据 |
|---|---|
| 重命名 `a` → `b` | 老行只有 `a`，新代码读 `b` 得 `null`；数据没搬 |
| 类型变更 `string` → `int` | 老值类型不符，读侧又不校验，业务会拿到错类型 |
| 结构变更（标量 ↔ 对象） | 同上 |
| 加 `unique_keys` | 老数据可能已经冲突，索引建不出来 |
| 拆表 / 合表 | 数据要搬家 |
| 批量修复（值算错了） | 与模式无关，但同样要真的跑一遍 |

其余（加字段、删字段、加 `Enum` 值）不需要动数据。

## 5. 三个容器：`Memory`、`Session`、`Store`

### 5.1 `Memory`：VM 执行级

```hola
Memory {
    Shape {
        name: "prefs"
        Property { name: "theme" data_type: Enum { values: ["light","dark"] } default: "light" }
        Property { name: "addr"  data_type: "address" }
    }

    Schema {
        name: "draft"
        Property { name: "title" data_type: "string" required: true }
    }
}
```

| 属性 | 说明 |
|---|---|
| 无 | `Memory` 是**命名空间**，没有 `name`、没有 `lifetime`；子对象是 `Shape` / `Schema` |

**`Memory` 只有一个档：本次执行。** 跨请求的两档不在它身上：同一会话的状态是
`Session`、永久数据是 `Store`（[session.md](./session.md)）——它们是**另一个容器**，
不是 `Memory` 的一个 `lifetime`。没有"进程级全局"这种档位。理由：

- 一次执行内单线程、按文档顺序，**没有并发写者**；
- 所以不需要 `_version` / CAS、不需要可见性规则、不需要淘汰、不需要重启语义；
- 代价必须明说：**任何需要留到下一次执行的东西，不能放 `Memory`**——按"只给这个会话看"
  还是"给所有人看"选 `Session` 或 `Store`。`Memory` 是执行内的作用域，不是缓存。

`Memory` 的值实现上就是 VM 的静态槽位（`GlobalGet` / `GlobalSet`，
`hola_vm/src/globals.rs`），每次执行一份、结束即销毁。

### 5.2 `locals` 与 `Memory` 是两件事

| | `locals` | `Memory` |
|---|---|---|
| 作用域 | **对象**：`Program` / `Action` / 元素各有一份 | **执行**：跨所有对象 |
| 子对象能读父对象的吗 | 不能（只能靠 `args` 传） | 能（同一个地址） |
| 声明在哪 | 该对象的 `locals:` 属性 | 顶层 `Memory { }` 块 |
| 表达式里怎么读 | `{{ locals.x }}` | **读不到**：必须先 `Load` 落地 |
| 怎么改 | `into:` 写回该对象的 `locals` | `Save` / `Update` |
| 寿命 | 该对象执行期间 | 整次执行 |

`locals` 不是数据模型：它没有形状、没有地址、不能 `Query`。它只是"这段对象自己的
变量"。要跨对象共享，用 `Memory`。

### 5.3 `Store`：持久

```hola
Store {
    Schema {
        name: "todo"
        unique_keys: ["title"]
        Property { name: "title" data_type: "string" required: true }
        Property { name: "done"  data_type: "bool"   default: false }
    }

    Shape {
        name: "config"
        Property { name: "page_size" data_type: "int" default: 30 }
    }
}
```

| 属性 | 说明 |
|---|---|
| 无 | `Store` 也是命名空间；子对象是 `Shape` / `Schema`。两者都由 store 维护 `_version`
（`Shape` 槽是整值的版本，`Schema` 表是每一行的版本） |

同一个 `Schema` / `Shape` 写进任何一个容器，**形状、身份、动词完全一样**，差别只有
一张表：

| 方面 | `Memory` | `Session` | `Store` |
|---|---|---|---|
| `_version` / `_created` / `_updated` | 没有 | 有 | 有 |
| 寿命 | 执行结束消失 | 会话结束 / 过期 | 一直 |
| 谁分配 `_id`（表） | VM 执行内计数器 | 会话内 | store |
| 失败回滚 | 没有（执行失败即整个值消失） | 没有（写就是写） | `Transaction` |
| 谁看得见 | 本次执行 | 同一会话 | 所有人 |
| 并发写 | 不存在 | last-write-wins（可用 `if_version`） | `if_version` / `Transaction` |

**历史写法兼容**：顶层裸写的 `Schema { … }` 等价于 `Store { Schema { … } }`。
`Store { }` 是显式形式，也是同一个文件既有 `Memory` 又有持久数据时的写法。

### 5.4 `Session`：一个会话，跨请求

```hola
Session {
    Shape {
        name: "wizard"
        Property { name: "step" data_type: "int" default: 1 }
    }
}
```

| 属性 | 说明 |
|---|---|
| 无 | `Session` 也是命名空间；子对象是 `Shape` / `Schema` |

三条与语言有关的规定（细节见 [session.md](./session.md)）：

1. **会话由宿主分配**（cookie / token），匿名请求也有会话，所以 `session.` 从第一屏就可用；
2. **登录会重签会话**，所以登录前写进 `session` 的值不保证保留——这是安全要求，不是实现细节；
3. **容量上限由实现定，超限是命令失败**（`session_too_large`），不静默截断。

`Session` 与 `user` 的分工：`user` 是**身份**（谁，宿主注入、只读），`session` 是
**状态**（这次会话知道什么，应用写）。

## 6. 动词

动词由**粒度**决定，不由容器决定。

### 6.1 单值槽（`Shape`）：`Load` / `Save` / `Update`

```hola
Load   { from: "memory.prefs"  into: "prefs" }
Update { to:   "memory.prefs"  value: { theme: "dark" }  into: "prefs" }
Save   { to:   "memory.prefs"  value: { theme: "light" addr: { city: "SH" zip: "200000" } }  into: "prefs" }
```

| 对象 | 属性 | 语义 |
|---|---|---|
| `Load` | `from`、`into` | 读整个值；从没写过就按 `default` 合成（§3.1） |
| `Save` | `to`、`value`、`into` | **整体替换**（不存在则建）；值必须满足 `Shape` |
| `Update` | `to`、`value`、`unset`、`into` | **`patch` 增量合并**；与 `UpdateObject` 是同一份实现 |

`Save` / `Update` 的区别就是 PUT 与 PATCH：前者是"重置成这份快照"，后者是"改这几个
字段"。两者都返回写后的值，靠 `into:` 绑定（[design.md](./design.md) §2.1）。

`unset` 的规定与 `UpdateObject` 完全相同（[data-objects.md](./data-objects.md) §3.2）；
`Save` 不接受 `unset`——整体替换本来就没东西要删。

两条附加规定：

- **校验在写入时做**：值不满足 `Shape`（类型不符、`required` 缺值、`Enum` 外成员、
  出现保留键）→ 命令失败，**不写入**，旧值保持原样；
- **`Store` 上的 `Save` / `Update` 接受 `if_version`**，语义与 `UpdateObject` 一致
  （版本不符 → 冲突错误）；`Memory` 没有版本，给了 `if_version` 是编译期错误。

### 6.2 表（`Schema`）：四个数据命令

`Query` / `CreateObject` / `UpdateObject` / `DeleteObject`，语义见
[data-objects.md](./data-objects.md)。对本层而言只有一条新规定：

**`name` / `from` 接受 `object.<name>` / `session.<name>` / `memory.<name>` 三种地址。** 其余
（`patch` 合并规则、`into:`、失败语义）一样，只是 `Memory` 不认 `if_version`（没有 `_version`）。

```hola
Query        { from: "memory.draft"  filter: {{ it.done == false }}  into: "drafts" }
CreateObject { name: "memory.draft"  value: { title: {{ locals.title }} }  into: "draft" }
UpdateObject { name: "memory.draft"  object_id: {{ locals.draft._id }}  value: { done: true } }
```

### 6.3 表达式里看不见容器

`{{ }}` 里只有 `locals`（以及宿主注入的 `user`）。`{{ memory.prefs.theme }}`、
`{{ session.wizard.step }}`、`{{ object.todo.title }}` 都是**编译期错误**：容器里的东西要先
`Load` 落到 `locals`（或 `Query` 落到 `locals`）。

这不是限制，是设计：语言没有赋值（[design.md](./design.md) §2），如果内存能直接出现在
表达式里，"这个值什么时候被谁改的"就只能靠通读全文才知道。`Load` 让跨作用域的读取
变成一条**看得见的命令**，也顺手解决了"子对象读不到父对象 `locals`"的隔离问题。

## 7. 合并

中文里"合并"有三件事，别混：

| 合并 | 例子 | 发生在 | 规则 |
|---|---|---|---|
| **声明合并** | 两个 `Memory { }` 块各声明一个 `Shape` | 链接时（编译期） | §7.1 |
| **值合并** | `Update { value: { theme: "dark" } }` | 运行期 | `patch`，[data-objects.md](./data-objects.md) §3.2 |
| **名字解析** | `Load { from: "memory.prefs" }` 找到那个槽 | 编译期定，运行期直接走 | §7.2 |

### 7.1 声明合并

`Memory { }` 和 `Store { }` 都可以写多个块，合成一个命名空间：

```hola
Memory {
    Shape { name: "prefs"  Property { name: "theme" data_type: "string" default: "light" } }
}

Memory {                                                // 另一处，或另一个文件
    Shape { name: "cursor" Property { name: "row" data_type: "int" default: 0 } }
}
```

规则（不然"自动合并"就是"看运气"）：

| 情况 | 结果 |
|---|---|
| 同名、字段不重叠 | 合并 |
| 同名、字段同名同 `data_type` 同 `default` | 去重（幂等，允许重复声明） |
| 同名、字段同名但 `data_type` / `default` 不同 | **编译期错误** |
| 复用的 `Shape` 名不存在 | **编译期错误** |

不接受"后写覆盖"：那样形状就变成顺序相关，`data_type` 的编译期检查也没法做了。

合并的边界是**一次编译的输入集合**：单文件就是一个文件，`serve` 模式是整个应用目录。
它不可能发生在"无限运行时"，因为 `Shape` 名要参与 `data_type` 的编译期检查。
所以准确说法是**链接时合并**。

### 7.2 一个名字只能有一个家

同一个 `name` 同时出现在 `Memory` / `Session` / `Store` 里是**编译期错误**，即使地址
前缀不同。

理由：`memory.prefs`、`session.prefs`、`object.prefs` 在字符串上只差几个字符，而"这条
数据谁能看见、重启后还在吗"必须一眼看得出。禁止重名，就没有看漏的机会。

## 8. 值的合法形状

| 层 | 允许的值 |
|---|---|
| 字段 | `null`、`bool`、`int`、`float`、`string`、`list`、`object`（嵌套深度上限同 [types.md](./types.md) §5.4） |
| 不允许 | 函数、迭代器、宿主对象、循环引用 |

"可序列化"是硬要求：容器存的是 JSON 等价物，不是内存图。**`Memory` 也不例外**——
内存值照样要能被 `patch`、能比较、能落日志，所以不放宽。写入一个不可序列化的值是
错误，而不是尽力而为。

`decimal` 与 `bigint`（[types.md](./types.md) §9.1）在容器与 JSON 里必须是**字符串**：
JSON 数字装不下任意精度，写成 `12.50` 会被某个解析器变成 `12.499999999998`。

## 9. 生命周期与可见性

| 操作 | `Memory` | `Session` | `Store` |
|---|---|---|---|
| `Load` | 从没写过 → 按 `default` 合成 | 同左（会话过期也视为没写过） | 同左 |
| `Save` | 整体替换 | 整体替换，`_version += 1` | 整体替换，`_version += 1` |
| `Update` | `patch` 合并 | `patch` 合并，`_version += 1` | `patch` 合并，`_version += 1` |
| `CreateObject` | 分配 `_id` | 分配 `_id`，`_version = 1` | 分配 `_id`，`_version = 1` |
| `UpdateObject` | `patch` 合并 | `patch` 合并，`_version += 1` | `patch` 合并，`_version += 1` |
| `DeleteObject` | 行消失，返回 `null` | 行消失，返回 `null` | 行消失，返回 `null` |
| `Query` | 读，不改任何东西 | 同左 | 同左 |

- `DeleteObject` 不级联：引用它的字段保持原值；
- `object_id` 不存在 → **错误**（不是 `null`）：写错目标不该被静默当成功；
- 版本不符（`if_version`）→ 冲突错误；只有 `Memory` 没有 `_version`，也就不认 `if_version`；
- `Session` 写入超过上限 → 命令失败（`session_too_large`，[session.md](./session.md) §5）。

可见性：同一 `Program` 的后续命令和表达式**立刻**看得见（三个容器都是），`into:` 的绑定在
命令结束（`Await` 之后）立刻生效。`Query` 每次都真的去读，不存在"值被缓存住"的情况；
`Session` 的写入对**同一会话的下一个请求**可见，对其他会话不可见。

## 10. 隔离与并发

这一节**只对 `Store` 有效**：

| 方面 | 要求 |
|---|---|
| 单行写入 | 原子（读-改-写不可交错），靠 `_version` 或 store 的锁 |
| `if_version` | 版本不符 → 冲突错误（[data-objects.md](./data-objects.md) §3.4） |
| 无 `if_version` 的更新 | last-write-wins |
| `Transaction` | 事务外不可见，提交后一次可见 |
| 多进程 | **禁止**：启动时对 `--store` 的 sidecar `*.lock` 加排它锁；第二个进程报错退出 |

实现分两层：

- **文件锁**：`highorder` 启动时对 `data.json` 旁的 `data.json.lock` 做 OS 级排它锁
  （Unix `flock`，Windows `LockFileEx`）。第二个使用同一 `--store` 的进程直接启动失败，不会出现
  两个进程同时服务一个 app。锁文件本身保留，锁随进程退出释放；保存快照是 temp + rename，
  所以锁放在 sidecar 而不是快照 inode 上。
- **进程内锁**：`AppState::lock_store` 覆盖“读快照 → 执行 → 写回”，同一进程的并发请求
  不会交错丢更新。Session 不拿这把锁，仍是 last-write-wins。

代价是 Store 请求串行；这是单写者模型的直接结果。

`Memory` 不需要任何一条：一次执行内单线程、按文档顺序、写完立刻可见，执行结束整个
命名空间消失。**"内存里的并发"在本版不是被忽略，是不存在**。

`Session` 在两者之间——它跨请求，所以会有并发，但没有事务：

| 方面 | `Session` |
|---|---|
| 并发写 | last-write-wins；需要严格语义时用 `if_version` |
| 读-改-写 | **不保证**可串行化（和 `Store` 不带 `if_version` 时一样） |
| 原子 | 不提供 `Transaction`；要原子就改进 `Store` |
| 可见性 | 同一会话的下一个请求看得见；别的会话看不见 |

## 11. 谁能看见、谁能改

| 问题 | 这条规范要求 |
|---|---|
| 一个容器归谁 | 应用（一台 `highorder` 进程 / 一个部署） |
| 一个请求能碰哪些地址 | 由宿主决定（权限不在语言层表达） |
| 会话归谁 | 一个会话（[session.md](./session.md) §2）；别的会话看不见 |
| `user` 是谁 | 宿主注入的**只读**上下文（[session.md](./session.md) §3），语言不定义认证 |

语言**不表达权限**：没有 `allow` / `deny` 语法。权限是宿主在 handler 里判断的
（拒绝即命令失败），或者应用自己用 `Branch { when: {{ "admin" in user.roles }} }` 判断。
理由是权限模型随部署变化，写进语言会把两者绑死。

## 12. 实现这一层要提供什么

按依赖顺序（每条都能独立验证）：

1. **`Shape` 注册表**：从 `.hola` 收集 `Shape.name`，供 `data_type` 的编译期检查，
   并做 §7.1 的声明合并。纯编译期，不依赖宿主；
2. **`Memory` 槽位**：为 `Memory` 里的每个 `Shape` / `Schema` 分配一个静态槽
   （`unit.declare_global`），读写走 `GlobalGet` / `GlobalSet` —— 这两条指令已经存在
   但**没有生产者**（[vm-testing.md](./vm-testing.md) §3.1），这一层就是它们的生产者；
3. **`Load` / `Save` / `Update` 的 handler**：`Save` / `Update` 用 `patch`
   （`hola_bytecode::convert::patch`），`Load` 用 `Property.default` 合成；
4. **`_id` 分配器**：执行内计数器（不持久、不保证可解析）；
5. **`data_type` 校验**：类型名、`Enum` 成员、嵌套 `Shape`；
6. **`Store`**：一个可以按键查找、按表遍历的持久化层（文件、SQLite、远端服务都行）；
   以及 **`Session` 的后端**（宿主内存 / `Store` / 外部），会话标识的分配与过期由宿主负责；
7. **`_version` 与冲突检测**（`Session` 与 `Store`）；
8. **原子边界**：`Transaction` 需要的 begin/commit/rollback；
9. **`patch`**：与 `Update` 共用同一份实现（[data-objects.md](./data-objects.md) §3.2）——
   它是纯函数，不依赖其余任何一条，所以排在实现顺序第一位；
10. **`unset`**：`patch` 的逆操作，按点分路径删键（§4.4）；
11. **区分"键不存在"与"值是 `null`"**：§4.4 全部规则的前提。文档式布局
    （`_id`/`_version`/`_created`/`_updated` + 一个 JSON 文档列）最省事；
    关系式布局也能做，但加字段要 `ALTER TABLE`，命中率低。

1–5 全在 VM 侧，不需要宿主、不需要并发；6–8 才是 `Store` 的工作。9（`patch`）是纯函数，
不依赖其余任何一条，所以最先做。

## 13. 未定

- **内存表写回 `Store`**：本版**不提供**自动写回。要持久就显式 `CreateObject` 到
  `Store`；"临时"和"持久"的边界不糊；
- **`Load` / `Save` / `Update` 的命名**：`Update` 与 `UpdateObject` 只差三个字符，
  可能在对象注册表里撞名字；备选是 `LoadMemory` / `SaveMemory` / `UpdateMemory`；
- **`locals` 要不要标形状**：`locals: prefs { theme: "light" }`（按 `Shape.name` 校验）
  可以让内存值也有编译期检查，但那会把 `locals` 拉进数据模型，与 §5.2 的"两件事"
  相反——需要单独决定；
- ~~`Schema` 的模式演进~~：已定，见 §2.4 / §4.3 / §4.4 与 [migration.md](./migration.md)。
  读侧规则覆盖加/删字段，其余变更由 `Migration` 承担；
- **引用完整性**：`data_type: "user_id"`、`lookup` 要不要在删除时检查；
- **多 store**：一个 `Transaction` 只碰一个 store（[data-objects.md](./data-objects.md) §4.8）；
- ~~`Enum` 的演进~~：已定，见 §2.3 末行——加值不动数据，删值靠迁移清理，
  语言层不强制“表里必须先没有该值”；
