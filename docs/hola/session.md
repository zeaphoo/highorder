# 会话与用户：跨请求的那一份状态

界面与服务端来回交互，必须有两样东西是**跨请求**的：**这个请求是谁发的**（`user`），
以及**这次会话里已经知道了什么**（`session`）。本文定义这两件事。

> 状态：**已实现**。`Session` 声明、`session.` 地址、跨执行快照、
> HTTP `ho_session` cookie、TTL/容量、`ClearSession`/`Logout` 均已接通。
> 服务端身份由可信宿主的 `X-HighOrder-User` / `-Name` / `-Roles` 头解析；
> 配置 `--auth-token` 时还必须带匹配的 `X-HighOrder-Auth`。首次从匿名变为
> 已认证时会重签 cookie（防会话固定）；cookie 支持 `Secure`（`--cookie-secure`）。
> 会话表可持久化到 JSON（`--session-store PATH`，与 Store 一样有排它 `.lock`）。
>
> 相关：[data-model.md](./data-model.md)（`Shape` / `Schema` / 容器）、
> [data-objects.md](./data-objects.md)（动词）、[failure.md](./failure.md)（失败）、
> [serve.md](./serve.md)（URL 空间）。

## 1. 三个容器，按"谁看得见"分开

| 容器 | 寿命 | 谁看得见 | 地址 | 典型内容 |
|---|---|---|---|---|
| `Memory` | **一次执行** | 本次执行 | `memory.<name>` | 中间量、聚合的累加器 |
| **`Session`** | **跨请求** | **同一个会话**（一个用户 / 一个浏览器） | **`session.<name>`** | 向导步骤、筛选条件、未提交的购物车、闪存提示 |
| `Store` | 永久 | 所有人（受权限约束） | `object.<name>` | 业务数据、用户资料、已下单 |

三者共用同一套 `Shape` / `Schema`、同一套动词、同一套 `patch`。差别只有寿命和可见范围。

**没有第四种"全局"容器**：进程级缓存用 `Store` 表达就够了，多一个容器就多一层"谁先看到"
的问题。

## 2. `Session`：会话容器

```hola
Session {
    Shape {
        name: "wizard"
        Property { name: "step" data_type: "int" default: 1 }
    }

    Schema {
        name: "draft_line"
        Property { name: "sku" data_type: "string" required: true }
        Property { name: "qty" data_type: "int"    default: 1 }
        unique_keys: ["sku"]
    }
}
```

| 属性 | 说明 |
|---|---|
| 无 | `Session` 是**命名空间**，没有 `name`；子对象是 `Shape` / `Schema` |

动词与 [data-model.md](./data-model.md) §6 完全一致，只是地址前缀换成 `session.`：

```hola
Load         { from: "session.wizard" into: "wizard" }
Update       { to: "session.wizard" value: { step: {{ locals.wizard.step + 1 }} } into: "wizard" }
CreateObject { name: "session.draft_line" value: { sku: {{ locals.sku }} } }
Query        { from: "session.draft_line" into: "lines" }
```

| 方面 | 规定 |
|---|---|
| 会话是谁 | 宿主分配（cookie / token / 请求头）；**语言不定义传输方式** |
| 匿名 | 匿名请求**也有会话**，所以 `session.` 从第一屏就可用 |
| `_id`（表） | 容器分配，会话内唯一 |
| `_version` | **有**（跨请求可能有并发写），默认 last-write-wins；需要时用 `if_version` |
| 过期 | 宿主配置 TTL。过期视同"从没写过"：`Load` 得 `default`，写入则新建会话 |
| 上限 | **实现必须设一个**（cookie 场景是 4 KiB），超限是错误 `session_too_large`，**不静默截断** |
| 跨设备 | 不共享。要跨设备就进 `Store` |
| 与 `Store` 同名 | 仍然不允许（[data-model.md](./data-model.md) §7.2 扩展到三个容器） |

### 2.1 登录会重签会话

登录成功后，宿主**必须换一个新的会话标识**（防会话固定攻击）。因此：

| 后果 | 说明 |
|---|---|
| 登录前写进 `session` 的东西**不保证保留** | 想让它在登录后还在，登录前就别写 session，或者登录后重新写 |
| `session` 只放"这次会话的临时状态" | 向导步骤、筛选条件 |
| 用户级持久数据放 `Store` | 带 `user_id` 字段，不是第四个容器 |

这条是规范要求，不是建议：不重签会话的实现，等于把"用户登录前拿到的会话标识"直接升级成
已登录会话。

## 3. `user`：每请求的只读上下文

`user` 是一个**根变量**，任何表达式都能读，与 `locals` 同层但**只读**
（[expressions.md](./expressions.md) §6）。

```hola
Branch {
    when: {{ "admin" in user.roles }}
    ConsoleOut { text: {{ "hello " + user.name }} }
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `anonymous` | `bool` | 未登录为 `true` |
| `id` | `string` | 用户标识；匿名时为 `null` |
| `name` | `string` | 显示名；宿主没给就是 `null` |
| `roles` | `list` | 权限角色；**语言不解释**，只让表达式判断 |

其余字段由宿主扩展（同一个对象），语言不枚举。

| 方面 | 规定 |
|---|---|
| 谁填 | **宿主**：从会话 / 令牌解析出来再注入。语言不定义认证 |
| 可写吗 | **不**。改用户资料用 `Store`（`data-type: "user_id"` 那种关联） |
| 每次执行 | 一份，执行期间不变（不是可变全局） |
| 权限 | 仍然"不在语言层表达"（[data-model.md](./data-model.md) §11）：`roles` 是宿主给的，语言只负责让它可读、可判断 |
| 匿名时 | `user` 依然存在（`anonymous: true`），所以 `{{ user.id }}` 不炸，得 `null` |

`user` 与 `session` 的分工：**`user` 是身份（谁），`session` 是状态（这次知道什么）**。
身份由宿主维护，状态由应用写。

## 4. 命令

| 对象 | 属性 | 说明 |
|---|---|---|
| `Logout` | — | 结束会话：清 `session`、过期 cookie，并在本进程内吊销身份；之后 `user.anonymous` 为真 |
| `ClearSession` | — | 只清 `session` 里的数据，**保留身份**（例如"重新开始一次向导"） |
| `SetSession` | `session`、`user` | **兼容写法**，见下 |

`SetSession` 拆成两件事，各有正式写法：

| 旧写法 | 新写法 |
|---|---|
| `SetSession { session: { k: v } }` | `Save { to: "session.<name>" value: { … } }` |
| `SetSession { user: … }` | 语言层**不提供**：设置身份是认证的一部分，只能由宿主在登录流程里做 |

**认证不在语言层**：登录（密码 / OAuth / 短信）是宿主能力，由宿主提供的命令或
`Service` 完成；语言只规定两条不变量（下面）。

HTTP 宿主的身份头是 `X-HighOrder-User` / `-Name` / `-Roles`，可选 token 是
`X-HighOrder-Auth`。`Logout` 会在当前进程内把该 id 加入吊销表：后续请求即使
代理仍送同一个 `X-HighOrder-User`，`user` 也是匿名。宿主完成一次新的登录后，
必须在请求上带 `X-HighOrder-Login: 1` 来清除吊销；否则该 id 在进程重启前一直
是匿名。吊销表不落盘，重启后由宿主重新决定身份。
语言只规定两件它管得着的事：

1. 登录成功 → 宿主必须重签会话（§2.1），并让后续请求的 `user` 变；
2. `Logout` 之后 → `user.anonymous` 为真、`session` 读不到旧值。

## 5. 失败与错误码

| 情况 | 行为 |
|---|---|
| 写入超过容量上限 | 命令失败，`code: "session_too_large"`（可被 `on_error` 接，[failure.md](./failure.md)） |
| 会话已过期 | **不是失败**：读得 `default`，写入则新建（§2） |
| 宿主无法识别会话 | 读得 `default`；写则新建一个匿名会话 |
| 并发写 | last-write-wins；需要严格语义时用 `if_version`。宿主只保证每个会话的读写不撕裂，不把不同会话串行化 |

## 6. 与其它对象的关系

| 对象 | 关系 |
|---|---|
| `Shape` / `Schema` | `Session` 的两种子对象，与 `Memory` / `Store` 同一份定义 |
| `Load` / `Save` / `Update` / `Query` / `CreateObject` / … | 同一套动词，只是地址前缀是 `session.` |
| `locals` | 对象作用域；要跨对象共享用 `Memory`，要跨请求用 `Session` |
| `Validate` / `on_error` | 与其它命令一致：校验失败是值，写入失败是命令失败 |
| `Page` 的 `locals` | 本次渲染的局部值，**每次请求重算**；要跨请求就从 `session` 显式 `Load`，要存回去就显式 `Save`（[page.md](./page.md) §2） |

## 7. 后端与未定

- **会话后端**：默认进程内；`--session-store` 提供单节点持久化，**扩展名决定后端**：
  `.sqlite` / `.sqlite3` / `.db` 走 `SqliteSessionBackend`（WAL + 单事务整表替换），
  其他走 `JsonSessionBackend`（原子替换）；外部 Redis 等实现同一 `SessionBackend`
  trait 即可。语言不规定位置，只要求"过期与会话内唯一"两条语义不变（实现：
  `crates/highorder_core/src/sessions.rs`）；
- **身份头**：`X-HighOrder-User` 是登录名，`X-HighOrder-Name` 是显示名，
  `X-HighOrder-Roles` 是逗号分隔角色；没有 `X-HighOrder-User` 即匿名。
- **`session.` 与 `memory.` / `object.` 的重名检查**：现在规定"跨容器唯一"（三个前缀一起），
  是否过严要看实际使用；
- **`user` 的完整契约**：`roles` 的语义、头像这类扩展字段；
- **多设备同一用户**：两个会话同时登录同一用户时，`user` 级数据只能靠 `Store`；
- **闪存消息（flash）**：读一次就消失的语义要不要做成 `Session` 的一个特性（现在只能手动
  `DeleteObject`）。

## 8. 相关文档

- [data-model.md](./data-model.md)：`Shape` / `Schema`、三个容器、声明合并
- [data-objects.md](./data-objects.md)：`Load` / `Save` / `Update` / `Query` 的语义
- [expressions.md](./expressions.md) §6：根变量与绑定位
- [failure.md](./failure.md)：`on_error` 与错误码
- [serve.md](./serve.md)：URL 空间（会话传输方式不在语言里）
- [builtin-objects.md](./builtin-objects.md) §5.4：导航与界面命令
