# 迁移：`Shape` 改了，老数据怎么办

本文定义**模式变更的两半**：哪一半不用动数据（读侧规则），哪一半必须真跑一遍数据
（`Migration`）。数据模型本身见 [data-model.md](./data-model.md)。

> 状态：**已实现**。编译器把每个 `Migration` 降成一个处理单批的合成 Program；
> `highorder migrate FILE --store PATH` 负责循环、暂停、记账、空库基线与 JSON 快照。
> 失败目前报告数量，逐行 ID 列表待补。

## 1. 先分清哪一半

| 变更 | 需要动数据吗 | 靠什么 |
|---|---|---|
| 加字段 | ❌ | 读侧按 `default` 合成（[data-model.md](./data-model.md) §2.4） |
| 删字段 | ❌ | 数据留着变"休眠字段"，加回来就恢复（§4.4） |
| 加 `Enum` 值 | ❌ | 老值仍在清单里 |
| 重命名 `a` → `b` | ✅ | `Migration` |
| 类型变更 `string` → `int` | ✅ | `Migration` |
| 结构变更（标量 ↔ 对象） | ✅ | `Migration` |
| 删 `Enum` 值 | ✅ | `Migration`（清理非法值） |
| 加 `unique_keys` | ✅ | `Migration`（先解冲突） |
| 拆表 / 合表 | ✅ | `Migration` |
| 批量修复（值算错了） | ✅ | `Migration`（与模式无关，同一套机制） |

**一半靠读侧规则，一半靠真迁移。** 只做前一半就是我在设计时犯的错：它只解决"加字段"。

## 2. 一半：读侧规则（零迁移）

已定，见 [data-model.md](./data-model.md)：

| 规则 | 出处 |
|---|---|
| 读返回**完整文档**，包括当前 `Shape` 没声明的键 | §2.4 |
| 声明了但文档里没有的键，按 `default` 合成，没有则 `null` | §2.4 |
| 约束只管写入：创建查全部，更新只查写到的键 | §2.4 / §4.3 |
| 未声明键：新建禁止、更新时"行里本来有"允许、`unset` 任意 | §4.4 |

这套规则让**加字段、删字段不需要动数据**，也让双版本共存期的新旧代码都能读写同一行。

它做不到的是：**值本身不对**。重命名后新代码读 `null`、类型变更后拿到字符串——这些
只有搬数据才能解决，就是下面这半。

## 3. `Migration`

```hola
Migration {
    name: "004-rename-owner"
    pause_ms: 50                         // 可选，轮间隔（大表限速），默认 0

    pending: Query {
        from: "object.todo"
        filter: {{ it.assignee == null && it.owner != null }}
        limit: 500                       // 每轮取多少行，默认 500
    }

    // 剩下的子节点 = 每行执行的 body；it = 这一行
    UpdateObject {
        name: "object.todo"
        object_id: {{ it._id }}
        value: { assignee: {{ it.owner }} }
        unset: ["owner"]
    }
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `name` | ✅ | 全局唯一；**顺序由它决定**（字典序），见 §6 |
| `pending` | ✅ | 一个 `Query`，声明"什么算还没迁移完"。**不能有 `into:`**（行由平台给） |
| `pause_ms` | | 轮间隔毫秒，默认 0 |
| 子节点 | ✅ | **每行**执行一次的命令序列；`it` 绑定到这一行 |

表名不单独声明：从 `pending.from` 取。两个属性说同一件事迟早会冲突。

`pending` 里 `limit` 写成多大就多大，跟普通 `Query` 一个意思——它是"一轮处理多少"，
一个字段，不另造 `batch:`。

## 4. 执行语义

平台循环：**`pending` 取一批 → 每行跑一遍 body → 直到 `pending` 返回 0 行**。

| # | 规则 |
|---|---|
| 1 | 每行一个事务（跨 body 里写的所有表）。一行失败不影响其他行 |
| 2 | 幂等由 `pending` 条件保证：换过的行不再满足条件，重跑安全 |
| 3 | 平台记账 `{ name, started_at, finished_at, rows }`；跑过的跳过 |
| 4 | 失败：`on_error` 挂掉的行**留在 `pending` 里**——跑完之后剩下的就是"修不掉的"，天然的报告 |

这里没有 `while`，也不需要作者写循环。迁移的作者只声明**两件事**：什么算没完（`pending`），
以及每行怎么改（body）。循环、分批、断点是平台的事。

> "只要还有没迁移完的行就再跑一遍"——这句话本身是声明式的，
> 不是可变状态上的迭代。

## 5. 空库基线

新环境建库时，如果把 `001`…`004` 全跑一遍，它们会按**当年的形状**写数据，最后得到
一张错表。

| 规则 | |
|---|---|
| 判定 | 记账表为空 **且** 目标表不存在 = 空库 |
| 行为 | 按**当前** `Schema` 直接建表；所有已存在的 `Migration` 记为已完成，**不执行** |

（与 Rails / Django 的基线规则相同。）

## 6. 身份与顺序

| 项 | 规定 |
|---|---|
| 身份 | `name`，全局唯一（与 `Function` / `Action` 同一条规则，[modules.md](./modules.md) §3） |
| 顺序 | `name` 的字典序。惯例前缀 `004-` 这类零填充编号 |
| `order:` | ❌ 不提供。顺序只有一个来源 |
| 编译期检查 | `name` 撞车 → 编译错误 |

## 7. 放哪：不要求目录

**任意位置的 `.hola` 都可以声明 `Migration`。** 目录无语义、路径不参与命名——这条规则
（[modules.md](./modules.md) §2）对所有声明一视同仁，不给 `Migration` 开特例。

| | |
|---|---|
| 发现方式 | 编译产物的声明表，不是扫目录 |
| 建议（非规则） | 编号跨文件容易撞；想省心就集中放，按业务分（`todo/migrations.hola`）也行 |
| 编译 | 和应用**一起编译**。`highorder migrate` 从同一个 `Unit` 里挑出所有 `Migration` |

## 8. 限制

迁移跑在**部署期**，不进请求路径。几条硬限制，编译器检查（顺着 `InvokeAction` 查可达性）：

| 禁止 | 为什么 |
|---|---|
| `Fetch` | 跑一半发出去的网络请求回滚不了 |
| `Publish` | 同上 |
| `Serve` / `Service` | 迁移不是服务 |

### `filter` 里的未知字段合法

`004-rename-owner` 的 `pending` 要读 `owner`，而当前 `Schema` 里已经没有这个字段。

```
filter 引用未声明字段 → 不是编译错误
代价：不可下推 → 全表扫描（迁移本来就分批，接受）
```

这与"读返回完整文档、写才是契约"是同一条原则——读是数据，写是契约
（[data-model.md](./data-model.md) §2.4）。

### 写老键

迁移可能写一个**当前 `Schema` 已删掉**的键（逐级升级时）。现有规则已经覆盖：
"行里本来就有"的未声明键允许写（[data-model.md](./data-model.md) §4.4）。

所以 `v1 → v2 → v3` 逐级升级不会失败：`002` 跑在 v1 数据上时键还在 ✓，
`003` 再 `unset` 掉 ✓。顺序由 `name` 保证。

### body 可以写多张表

`pending` 只对一个表计数（它是进度指标），但 body 可以写别的表——拆表、合表、反规范化
都需要。跨表的原子性由"每行一个事务"提供。

## 9. 失败与报告

| 情况 | 行为 |
|---|---|
| 某行 body 失败，且没有 `on_error` | **中止整个迁移**，不标记完成。修完重跑（幂等） |
| 某行 body 失败，有 `on_error` | 记录后跳过。该行仍满足 `pending`，跑完留在待办里 |
| 平台进程崩了 | 已提交的行不受影响；重跑从 `pending` 继续 |

报告输出（`highorder migrate`）：

```
004-rename-owner   done    rows=1280  failed=3
  failed: t_91  unknown field "asignee" in todo
  failed: t_204 ...
```

`failed` 里剩下的就是需要人处理的——修数据，或者改迁移的 `pending` 条件。

## 10. 不做的事

| 不做 | 理由 |
|---|---|
| **回滚** | 只做**前滚**。写错了就再写一个迁移；真回滚 = 从备份恢复（实现层的事） |
| **`_schema_version`** | 见 [data-model.md](./data-model.md) §4.4——迁移是一次性动作，不是每次读的副作用 |
| **SQL / DDL 文件** | 语义在 `.hola` 里，编译器产出后端无关的东西；store 负责落地 |
| **`order:` 属性** | 顺序只有 `name` 一个来源 |
| **`schema:` 属性** | 表名从 `pending.from` 取 |

## 11. 几个具体形状

### 重命名 + 清理

```hola
Migration {
    name: "004-rename-owner"
    pending: Query {
        from: "object.todo"
        filter: {{ it.assignee == null && it.owner != null }}
        limit: 500
    }
    UpdateObject {
        name: "object.todo"
        object_id: {{ it._id }}
        value: { assignee: {{ it.owner }} }
        unset: ["owner"]
    }
}
```

### 类型变更（坏行不阻断）

```hola
Migration {
    name: "005-price-to-int"
    pending: Query {
        from: "object.item"
        filter: {{ it.price is string }}
        limit: 500
    }
    UpdateObject {
        name: "object.item"
        object_id: {{ it._id }}
        value: { price: {{ it.price as int }} }
        on_error: ConsoleOut { text: {{ "skip " + it._id + ": " + error.message }} }
    }
}
```

跳过的行仍满足 `pending`，跑完后列在 `failed` 里——这就是"哪些数据要人手修"。

### 删 `Enum` 值

```hola
Migration {
    name: "006-drop-urgent"
    pending: Query {
        from: "object.todo"
        filter: {{ it.priority == "urgent" }}
        limit: 500
    }
    UpdateObject {
        name: "object.todo"
        object_id: {{ it._id }}
        value: { priority: "normal" }
    }
}
```

注意顺序：先跑这个迁移，再从 `Enum.values` 里删掉 `"urgent"`。

### 加 `unique_keys`

分两步：一个迁移先解冲突（比如拼上 `_id` 后缀），另一个部署再加 `unique_keys`。
索引建不出来时 store 报错，不会静默。

## 12. 未定

- **多实例并发跑迁移**：规范只要求"同一时刻只有一个 `highorder migrate` 在跑"；
  锁放实现层（store 行锁 / 文件锁）还是平台协调层，未定；
- **可达性检查的边界**：`Migration` → `InvokeAction` → `Fetch` 能不能必然查出来，
  取决于编译期名字解析的完成度；
- **`pause_ms` 的上限与默认值**：现在默认 0；大表上是否需要按"每秒行数"表达，未定；
- **迁移的测试**：在测试库上跑一遍的机制（fixture + 断言），未定；
- **`Transaction` 用在迁移里**：一行一个事务已经够了，显式 `Transaction` 是否需要，未定。

## 相关

- [data-model.md](./data-model.md) §2.4 / §4.3 / §4.4：读侧规则与写侧三条
- [data-objects.md](./data-objects.md) §3.2：`patch` 与 `unset`
- [query.md](./query.md)：`pending` 用的就是普通 `Query`
- [modules.md](./modules.md)：名字全局唯一、目录无语义
- [language-spec.md](./language-spec.md) §7：`$` 不用作标识符、`_` 保留给元数据
