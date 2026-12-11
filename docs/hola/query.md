# 查询：`filter` 是表达式，语义由规范定，差异由实现层吸收

本文定义**从表里读一批行**这件事：`Query` 与 `Aggregate`。

> 状态：**部分实现**：`Query.from` + `filter` + `order_by`/`limit`/`offset`/
> `Query` 的 `filter`/`order_by`/`limit`/`offset`/`total_into`/`into` 已在 `Memory` 上落地；
> `Schema.index` 可写但当前实现忽略（只影响性能）；`Aggregate` 未实现。
>
> 相关：[data-objects.md](./data-objects.md)（读写的动词）、[data-model.md](./data-model.md)
> （地址与三个容器）、[expressions.md](./expressions.md)（表达式与根变量）、
> [types.md](./types.md)（比较与排序）。

## 1. 分层：谁负责什么

| 层 | 负责 | 不负责 |
|---|---|---|
| **规范**（本文） | `filter` 的语义、`null` 与比较、排序、分页、聚合的空集语义 | 不写 SQL，不写任何后端 |
| **编译器** | "含义的编译"：把 `{{ }}` 编成**后端无关的谓词 + 参数表**；检查子集、字段、类型 | 不生成 SQL，不知道 SQLite 存在 |
| **store 实现层** | 把谓词翻成本后端的执行形式，并**吸收语义差异** | 不改变语言语义 |

一条硬规则把三层绑在一起：

> **实现层可以转换，但不许改变语义；转换不了就报错。**

## 2. `Query` 的形状

```hola
Query {
    from: "object.todo"
    filter: {{ it.done == false && it.owner == user.id }}
    order_by: "-_created"
    limit: 30
    offset: 0
    total_into: "total"
    into: "todos"
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `from` | ✅ | 地址：`object.<name>` / `session.<name>` / `memory.<name>`（[data-model.md](./data-model.md) §1） |
| `filter` | | `{{ }}` 表达式；`it` 是当前行（§3） |
| `order_by` | | 字段名，`-` 前缀倒序；可以是列表（多键）；保留键写 `_created` |
| `limit` / `offset` | | 分页；给 `offset` 必须给 `order_by`（否则次序不定，分页会漂） |
| `total_into` | | 同条件的行数绑到 `locals`（§6） |
| `into` | ✅ 命令位置 | 结果列表绑到 `locals` |

同一个对象有两种位置（命令位置执行、`model:` 位置只是描述），见
[data-objects.md](./data-objects.md) §2.1。

## 3. `filter` 是表达式

```hola
filter: {{ it.done == false }}          // ✅
filter: "it.done == false"              // ❌ 编译期错误：filter 必须是 {{ }}
```

| 方面 | 规定 |
|---|---|
| 形态 | **必须是 `{{ }}`**。字符串是旧写法，编译期报错并给出改写 |
| `it` | 当前行；`it.foo` 是字段访问（`it` 的绑定位见 [expressions.md](./expressions.md) §6.1） |
| 顶层 | **必须是布尔表达式**。`{{ it.title }}` 是编译期错误——HOLA 的真值表（`""`、`[]`、`{}` 为假）属于语言层，不进下推子集 |
| 外部值 | 其它根变量（`user`）与 `locals` 出现在 `filter` 里是合法的：它们被**求值成常量**，作为参数传下去 |
| 省略 | 等于全表 |
| 求值位置 | 见 §5：由谓词决定，不由作者决定 |

## 4. 可下推子集

**"可下推"是语言层的规定，不是后端能力**：这份子集是"任何后端都能忠实执行"的那部分，
超出它就是编译期错误。这样同一份 `.hola` 在任何 store 上给出同样的结果。

| 构造 | 写法 | 语义（由语言定） |
|---|---|---|
| 布尔 | `&&` `\|\|` `!` | 短路，返回布尔（[expressions.md](./expressions.md) §5.4） |
| 比较 | `==` `!=` `<` `<=` `>` `>=` | 同 [types.md](./types.md) §5.3：`1 == 1.0` 为真；字符串按码点相等、按**字节序**比大小 |
| 集合 | `in` | 左值在右侧列表里 |
| 空值 | `it.x == null` / `it.x != null` | **不是**"等于空值"，是 HOLA 的 `null` 判断 |
| 字段 | `it.x` | 单层字段访问 |
| 字面量 | `false`、`30`、`"urgent"` | —— |
| 外部常量 | `user.id`、`locals.status` | 编译期标成参数，运行期代入 |

**不在这份子集里**（编译期错误）：

| 不支持的 | 为什么 | 该怎么办 |
|---|---|---|
| 函数调用（含 `len`） | 各后端保真成本差异巨大（`lower` 在 SQLite 是 ASCII-only） | 先在 VM 里算好，当参数传下去 |
| 算术（`+ - * / %`） | 整数除法、精度、`null` 传播在后端各不相同 | 同上 |
| 正则 | 后端支持零散（SQLite 要扩展，PG 是 `~`） | 用 `Function` 在 VM 里过滤 |
| 下标 / 切片 | 列表语义不在存储层 | 同上 |
| 跨表引用 | 没有 join 的语言表达（未定） | 分两次查，或改进数据模型 |
| `?:` / `??` | 会引入求值顺序 | 同上 |
| 嵌套字段 `it.a.b` | 存储里是 JSON 列，能否下推未定 | 见 §9 |

## 5. 编译产物：后端无关的谓词 + 参数表

编译器交给 store 的是**两样东西**：

```text
谓词（结构化的、不含字面量中的外部值）
参数表 ["u_123"]
```

三条要求：

| 要求 | 理由 |
|---|---|
| **参数化** | 外部求出来的值只能出现在参数表里，不能拼进谓词。**注入面为零**，因为谓词是编译器生成的，用户输入到不了谓词本体 |
| **可序列化** | 远端 store 要能收到它（形状与编码属于字节码契约，不在本文） |
| **稳定编码** | 同一个表达式 → 同一份编码，便于缓存与去重 |

编译器在编译期做三件事：检查是否在子集内、检查字段是否存在（`Schema` 已知时）、
检查比较两边类型相容。**它不生成 SQL——SQL 是某个后端的执行形式。**

## 6. 排序、分页与总数

| 方面 | 规定 |
|---|---|
| 字符串排序 | 按 **UTF-8 字节序**（等价于码点序），**大小写敏感**；不用 locale collation |
| 稳定排序 | 实现必须在末尾追加 `_id`（升序）作为 tiebreaker，否则翻页会看到重复/漏行 |
| `order_by` 多键 | 列表，顺序有意义：`order_by: ["-done", "title"]` |
| `offset` | 必须同时有 `order_by`；`limit`/`offset` 的截断发生在**所有过滤之后** |
| `total_into` | 与结果**同一条件、同一快照**；不受 `limit`/`offset` 影响 |
| 失败 | `from` 的名字解析不到 → 编译期错误；`filter` 越界 → 编译期错误；store 执行失败 → 命令失败（可被 `on_error` 接，[failure.md](./failure.md)） |

**为什么排序语义要写在规范里**：不写，SQLite 会用 `BINARY`、PG 会用数据库默认 collation，
同一份 `.hola` 在两台机器上排出两种顺序。写成"字节序"之后，SQLite 天然满足，PG 必须显式
`COLLATE "C"`，MySQL 必须 `utf8mb4_bin`——**差异由实现层吸收**，这正是分层的意义。

## 7. `Aggregate`：分组与聚合

```hola
Aggregate {
    from: "object.todo"
    filter: {{ it.done == true }}
    group_by: "owner"
    count: "n"
    sum:   { amount: {{ it.amount }} }
    min:   { first_at: {{ it._created }} }
    max:   { last_at:  {{ it._created }} }
    avg:   { mean: {{ it.amount }} }
    order_by: "-n"
    into: "stats"
}
```

| 属性 | 说明 |
|---|---|
| `from` / `filter` | 与 `Query` 相同（同一份子集、同一份 `it`） |
| `group_by` | 字段名，或字段名列表；省略 = 整个结果集一组 |
| `count` | 值是一个名字：该组的行数 |
| `sum` / `min` / `max` / `avg` | 值是 `{ 名字: {{ 表达式 }} }`；表达式只能是**字段或字段的常量运算**，同一份子集规则 |

**结果形状**：每个分组一行，键是 `group_by` 的字段名 + 聚合名：

```hola
// group_by: "owner", count: "n", sum: { amount: … }
[ { owner: "u_1", n: 3, amount: 120 }, { owner: "u_2", n: 1, amount: 30 } ]
```

**空集合语义由语言定**（后端必须补，SQL 的 `SUM` 对空集返回 `NULL`）：

| 聚合 | 空集 / 全 `null` 时 |
|---|---|
| `count` | `0` |
| `sum` | `0` |
| `avg` / `min` / `max` | `null` |

没有分组、结果集为空时：`Aggregate` 得 `[]`（不是一行全 0）。要"总是有一行"，用 `group_by` 之外的条件判断。

## 8. `Schema.index`：声明索引

```hola
Schema {
    name: "todo"
    index: ["owner", "_created"]        // 复合索引，顺序有意义
    Property { name: "owner" data_type: "string" required: true }
    Property { name: "done"  data_type: "bool"   default: false }
}
```

| 方面 | 规定 |
|---|---|
| 语义 | **没有**。索引只影响性能，不影响任何结果 |
| 实现 | 怎么建（`CREATE INDEX` / B 树 / 跳表）是后端的事；实现可以忽略它，但必须在自己文档里说明。当前 `Memory` 实现解析该属性并忽略 |
| 与 `unique_keys` 的区别 | `unique_keys` 是**约束**（冲突即错误），`index` 是**提示** |

有了索引，`filter` + `order_by` 才有意义；没有索引也不会错，只是慢。

## 9. 与其它对象的关系

| 对象 | 关系 |
|---|---|
| `Foreach.model` / `TableColumn.data` | `Query` 在 `model:` 位置只是**描述**，由渲染器执行（[data-objects.md](./data-objects.md) §2.1） |
| `Load` / `Query` | `Load` 读单值槽，`Query` 读表；两者都进 `locals` |
| `values.md` 的 `sort` | 字段语法与 `order_by` 完全一致（`"-created"`），但一个在 VM 里、一个在 store 里 |
| `Function` + `filter(list, "fn")` | 值层过滤，不下推；表里过滤用 `Query.filter` |
| `Aggregate` vs `Function` 里的累加 | 能下推就用 `Aggregate`；`Memory` 累加器是最后手段（[flow.md](./flow.md) §5） |

## 10. 未定

- **嵌套字段**：`it.addr.city` 能不能进 `filter`？取决于存储里 object 是 JSON 列还是子表，
  两条路的子集不一样；
- **`order_by` 是否允许表达式**（`order_by: {{ len(it.title) }}`）：会让"稳定排序"变复杂；
- **游标分页**（keyset）替代 `offset`：深分页时 `OFFSET` 很贵，但游标需要有序键；
- **`total` 的代价**：大表 `COUNT(*)` 可能和查询本身一样贵，是否需要"可选/近似"；
- **多表 / join**：语言层没有表达，`filter` 里的跨表引用现在是错误；
- **`memory.` / `session.` 作为源**：它们没有索引，下推会退化成扫描——语义不变，但
  "可下推"在这两个容器上等于"必定要扫全表"，要不要在文档里提示；
- **`Aggregate` 的 `group_by` 多字段**：结果行的键怎么命名（现在是字段名，多字段会撞）。

## 11. 相关文档

- [data-objects.md](./data-objects.md)：`Query` 的两个位置、`into:`
- [data-model.md](./data-model.md)：三个容器与地址前缀、`Schema`/`Shape`
- [expressions.md](./expressions.md)：表达式语义、根变量与绑定位
- [types.md](./types.md)：相等、比较、排序规则
- [values.md](./values.md)：`sort` 的字段语法、聚合与高阶函数
- [failure.md](./failure.md)：查询失败如何被 `on_error` 接住
