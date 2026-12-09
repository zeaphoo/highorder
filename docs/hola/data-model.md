# 数据模型：存储里的东西

本文定义 `Query` / `CreateObject` / `UpdateObject` / `DeleteObject` /
`Transaction`（[data-objects.md](./data-objects.md)）操作的**对象是什么**。没有这一层，
那些命令只能描述参数，无法描述行为。

> 状态：**规范草案，全部未实现**。写下来是为了让数据命令有可依据的语义，也为了
> 明确"实现这一层需要提供什么"。

## 1. 三层：模式、行、引用

| 概念 | 是什么 | 由谁定义 |
|---|---|---|
| **模式（schema）** | `ObjectMeta`：一张表长什么样 | 应用作者，写在 `.hola` 文件里 |
| **行（row）** | 一条数据，有 `_id`、版本、字段 | 宿主 store |
| **引用（reference）** | `object.<name>` 指向一张表；`{ name, object_id }` 指向一行 | 语言里的字符串 + 值 |

```hola
ObjectMeta {                 // 模式：名字 + 字段
    name: "todo"
    unique_keys: ["title"]
    Property { name: "title" data_type: "string" required: true }
    Property { name: "done" data_type: "bool" default: false }
}
```

应用里引用它就写 `"object.todo"`（`UpdateObject.name`、`Query.from`）。
`object.` 前缀表示"存储里的表"，与运行时对象（`Page`、`Modal`）区分开。

## 2. 行的形状

一行是**普通对象**（就是 `types.md` 里的 `object`），加上三个保留键：

| 键 | 类型 | 说明 |
|---|---|---|
| `_id` | `string` | 主键。由 store 生成，客户端不指定 |
| `_version` | `int` | 每次成功写入加一。用于 `if_version` 的乐观并发 |
| `_created` / `_updated` | `string` | ISO 时间戳，由 store 维护 |

保留键在**读写里都可见但不可写**：`value` 里出现 `_id` / `_version` / `_created` /
`_updated` 是错误（不是"试试看"）。这样"用 patch 改 id"这种破坏不会发生。

字段类型由 `Property.data_type` 声明；写入时**不强制转换**（`"1"` 写进 `int` 字段
是错误，不做隐式 `as`）。

## 3. 值的合法形状

| 层 | 允许的值 |
|---|---|
| 字段 | `null`、`bool`、`int`、`float`、`string`、`list`、`object`（嵌套深度上限同 `types.md` §5.4） |
| 不允许 | 函数、迭代器、宿主对象、循环引用 |

"可序列化"是硬要求：store 存的是 JSON 等价物，不是内存图。写入一个不可序列化的
值是错误，而不是尽力而为。

## 4. 生命周期

| 操作 | 语义 |
|---|---|
| `CreateObject` | 生成 `_id`、填 `Property.default`、`_version = 1`；返回整行 |
| `UpdateObject` | 按 `patch`（[data-objects.md](./data-objects.md) §3.2）合并；`_version += 1`；返回整行 |
| `DeleteObject` | 行消失；返回 `null`；不级联（引用它的字段保持原值） |
| `Query` | 读，不改 `_version` |

### 4.1 唯一键

`unique_keys` 里的字段组合在表内唯一。冲突写入是错误
（`a todo with this title already exists`），不是"覆盖"。

### 4.2 必填与默认值

- `Property.required: true` 的字段在 `CreateObject` 时必须有值（或由 `default` 填）；
- `default` 只在创建时用，更新时不动没提到的字段（`patch` 语义本来如此）。

## 5. 谁能看见、谁能改

| 问题 | 这条规范要求 |
|---|---|
| 一张表归谁 | 应用（一台 `highorder` 进程/一个部署） |
| 一个请求能碰哪些表 | 由宿主决定（权限不在语言层表达） |
| `user` 是谁 | 宿主注入的上下文变量（[expressions.md](./expressions.md) §6），语言不定义认证 |

语言**不表达权限**：没有 `allow`/`deny` 语法。权限是宿主在 handler 里判断的
（拒绝即命令失败）。理由是权限模型随部署变化，写进语言会把两者绑死。

## 6. 隔离与并发

| 方面 | 要求 |
|---|---|
| 单行写入 | 原子（读-改-写不可交错），靠 `_version` 或 store 的锁 |
| `if_version` | 版本不符 → 冲突错误（[data-objects.md](./data-objects.md) §3.4） |
| 无 `if_version` 的更新 | last-write-wins（不保证合并语义可串行化） |
| `Transaction` | 见 [data-objects.md](./data-objects.md) §4：事务外不可见，提交后一次可见 |
| 多进程 | 不在本版范围（假定一个 store 由一个宿主进程拥有） |

## 7. 实现这一层要提供什么

清单，供实现时对照（也是"为什么它还没实现"的答案）：

1. **存储**：一个可以按键查找、按表遍历的持久化层（文件、SQLite、远端服务都行）；
2. **模式装载**：从 `.hola` 的 `ObjectMeta` 建表，处理加字段（迁移策略待定）；
3. **`_id` 生成**：单调或随机，只要唯一；
4. **版本与冲突检测**；
5. **原子边界**：`Transaction` 需要的 begin/commit/rollback；
6. **`patch` 实现**：与 `into:` 共用同一份（[data-objects.md](./data-objects.md) §3.2）。

其中 6 是纯函数，不依赖其余任何一条 —— 这也是为什么 `patch` 排在实现顺序第一位。

## 8. 未定

- **模式演进**：给已有的表加字段/改类型怎么办（迁移、老行补默认值）；
- **引用完整性**：`data_type: "user_id"`、`lookup` 要不要在删除时检查；
- **多 store**：一个 `Transaction` 只碰一个 store（[data-objects.md](./data-objects.md) §4.8）；
- **`Resource` / `Attribute` / `Enum`**：它们在 `builtin-objects.md` §4 里各有参数表，
  但语义（资源、枚举、属性）还没有像 `ObjectMeta` 这样定过；本版只把
  `ObjectMeta` + `Property` 当作数据模型的核心。
