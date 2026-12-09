# 默认 Hola 查询、表达式与模板对象

> 本文列出 `Query`、`Foreach`、`Match`、`Expr`、`Format`、`DataFormat` 等
> 查询与模板对象。核心对象、命令对象和内置函数见
> [builtin-objects.md](./builtin-objects.md)。
>
> `Query.filter` 是**字符串兼容槽位**；`Expr` 是**保留的内置表达式对象**。
> 规范表达式入口是 `{{ ... }}`，统一表达式规范见
> [expressions.md](./expressions.md)。

## 1. 查询、表达式与模板对象

### 1.1 Query

数据查询。

```hola
Query {
    from: "object.todo"
    filter: "(it.owner == user.user_id) and it.priority == 'high'"
    order_by: "-created"
    group_by: "priority"
    limit: 30
}
```

| 属性 | 说明 |
|---|---|
| `from` | 数据源，如 `object.todo` |
| `filter` | 过滤表达式 |
| `order_by` | 排序，`-` 表示倒序 |
| `group_by` | 分组字段 |
| `limit` | 数量限制 |
| `offset` | 偏移 |
| `into` | 命令位置必填：结果绑定到 `locals.<name>` |

同一个 `Query` 有两种位置：**命令位置执行**（必须给 `into`），`model:` 位置只是
描述。两种用法、写入口和事务见 [data-objects.md](./data-objects.md) §2.1。

### 1.2 LocalValue

读取 `locals` 中的字段。

```hola
LocalValue {
    field: "it.tags"
}
```

### 1.3 Foreach

声明式遍历。

```hola
Foreach {
    model: Query { from: "object.todo" limit: 30 }
    alt: PlainText { text: "no todo" }
    ElementOption {
        name: Format { format: "{it._id}" }
        element: PlainText { text: Format { format: "{it.content}" } }
    }
}
```

| 属性 | 说明 |
|---|---|
| `model` | 数据源，通常是 `Query` 或 `LocalValue` |
| `elements` / 子对象 | 每个元素的模板 |
| `alt` | 空数据时的替代内容 |

### 1.4 Match / CaseValue

多分支取值。

```hola
Match {
    value: Expr { expr: "locals.tag" }
    default: ""
    CaseValue {
        case: "work"
        value: Format { format: "it.tags__contains('work')" }
    }
}
```

| 对象 | 属性 |
|---|---|
| `Match` | `value`、`elements`（`CaseValue`）、`default` |
| `CaseValue` | `case`、`value` |

### 1.5 Expr / Format / DatetimeFormat（兼容对象）

这三个是**旧表达式的载体**：`Expr` 把一段字符串当表达式求值，`Format` 把一段
字符串当模板展开。本版把它们定义为兼容对象，并指向唯一的规范写法 `{{ ... }}`。

| 对象 | 属性 | 语义 | 状态 |
|---|---|---|---|
| `Expr` | `expr` | 把字符串当**表达式**求值：`Expr { expr: "it.done" }` ≡ `{{ it.done }}` | 未实现 |
| `Format` | `format` | 把字符串当**模板**展开：`Format { format: "{it.name}" }` ≡ `{{ it.name }}`（文本形式） | 未实现 |
| `DatetimeFormat` | `value`、`format` | 日期格式化 | **不可用**：语言里没有日期类型（[types.md](./types.md) §9） |

#### 模板语法（`Format.format`）

因为 `Format` 的 `format` 只是一个字符串，模板规则必须写死，否则每个渲染器都会
发明一套：

- `{路径}` 是占位符，`路径` 按**当前上下文**解析（与 `{{ }}` 同一套名字）：
  `{it.name}`、`{locals.title}`；
- 值按 [types.md](./types.md) §7 显示（`null` 显示为 `null`，字符串不带引号）；
- `{{` 与 `}}` 是字面花括号；
- 不闭合的 `{` 是错误；路径不存在得到 `null`（与表达式一致，不是空串）；
- 没有位置参数（第 N 个占位符取第 N 个值）：`Format` 只认名字。

> 与 VM 的关系：`hola_vm` 里有一条 `Kind::Format`（**位置** `{}` / `{:.2}`），
> 那是 `{{ }}` 字符串模板的底层指令，**没有生产者**（[vm-testing.md](./vm-testing.md)
> §3.1）。`Format` 对象走的是上面这套**命名**路径，两者不是同一个东西，不要混。

#### `{{ }}` 与 `Format` 的选择

新代码一律用 `{{ }}`：它是语言的一部分（有语法、有类型、有编译期检查），
`Format` 只是字符串。`Format` 保留的唯一理由是旧文件与旧渲染器。

### 1.6 DataFormat / DataFilter / DataExtract

用于从当前数据生成 `locals`。

```hola
DataFormat {
    DataFilter { keys: ["title", "_id", "tags"] }
    DataExtract { key: "tags" expr: "it.name" }
}
```

| 对象 | 属性 |
|---|---|
| `DataFormat` | 子对象列表 |
| `DataFilter` | `keys` |
| `DataExtract` | `key`、`expr` |

### 1.7 Locals

传递局部值的对象，属性自由定义。

```hola
Locals {
    todo_id: Format { format: "{it._id}" }
    check: Expr { expr: "it.done" }
}
```

## 2. 相关文档

- [language-spec.md](./language-spec.md)：语法与 `{{ }}` 表达式
- [expressions.md](./expressions.md)：表达式规范与兼容规则
- [builtin-objects.md](./builtin-objects.md)：核心对象、数据对象、命令对象、内置函数
- [ui-objects.md](./ui-objects.md)：界面对象
