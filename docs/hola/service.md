# 服务：`Serve`、`Service` 与 WebSocket

本文定义**一个应用怎么被服务**：静态资源与站点、无界面的数据端点、以及一条长连接。

> 状态：**已实现（服务端）**。`Service` 的 method/path/命令体/result 编译成端点 Program，
> 按 HTTP 方法/路径接入，也可走 `/_ho/api/call` 信封；`Serve.website`/`Serve.static`
> 已接入启动配置；`/_ho/api/ws` 支持 call/reply 与 topic 订阅/取消/推送；
> `auth:required`、`fallback:false` 与静态缓存策略已接入。
>
> 相关：[serve.md](./serve.md)（`/_ho/` 保留前缀与 SPA fallback）、
> [session.md](./session.md)（会话与身份）、[query.md](./query.md)（数据来源）、
> [failure.md](./failure.md)（失败与错误码）、[modules.md](./modules.md)（应用根）。

## 1. 三个概念，各管一件事

| 概念 | 管什么 | 有命令体吗 |
|---|---|---|
| `Serve` | **交付方式**：静态目录、站点入口、WS 端点 | 没有（它是配置） |
| `Service` | **一个对外端点**：方法 + 路径 + 输入形状 + 认证 + 返回值 | 有 |
| WebSocket | **`Service` 的第二种传输** + topic 订阅推送 | 不引入新模型 |

`Page`（[page.md](./page.md)）是第三种对外形态：它产出界面，不产出 `result`。

## 2. `Serve`

```hola
Serve {
    website: {
        from: "public"              // 相对应用根
        at: "/"
        fallback: true              // 未知路径回落 index.html（SPA）
    }

    static: {
        path: "/srv/media"          // 绝对路径
        at: "/media"
        cache: "immutable"
    }

    websocket: true
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `website.from` / `website.path` | ✅ 二选一 | 站点目录：`from` 相对应用根，`path` 绝对路径 |
| `website.at` | ✅ | URL 前缀，通常是 `/` |
| `website.fallback` | | `true` = 未知路径回落到 `index.html`（默认 `true`） |
| `static.from` / `static.path` | ✅ 二选一 | 静态目录，同样的两种写法 |
| `static.at` | ✅ | URL 前缀 |
| `static.cache` | | `"immutable"` / `"no-cache"` / 省略（按文件 `Last-Modified`） |
| `websocket` | | `true` 打开 `/_ho/api/ws` |

### 2.1 `from` 与 `path`

| 写法 | 含义 | 可移植性 |
|---|---|---|
| `from: "public"` | **相对应用根**（`modules.md` §2 里那个目录） | 跟着 `.hola` 一起走，可携带 |
| `path: "/srv/media"` | **文件系统绝对路径** | 与这台机器绑定：换机器要改 |

两条规则：

1. **互斥**：同一个目录对象里同时写 `from` 和 `path` 是编译期错误；
2. `from` **不许 `..` 越界**（`from: "../etc"` 是编译期错误）——应用根之外的东西只能走 `path`。

### 2.2 站点入口固定 `index.html`

`website` 不提供 `entry`：入口就是 `<站点目录>/index.html`。

| 情况 | 行为 |
|---|---|
| `index.html` 存在 | 正常 |
| 不存在 | **启动失败**（不是运行期 404）：缺入口是部署错误，早报比晚报好 |
| `fallback: true` 且路径未命中 | 返回 `index.html`（状态 200） |
| `fallback: false` 且路径未命中 | 404 |

### 2.3 一个应用最多一个 `Serve`

两个 `Serve` 就要定义"哪个 host、哪个端口、谁的 `website.at` 优先"——那是部署配置，不是语言。
重复声明是编译期错误。没有 `Serve` 时按默认：`website.at: "/"`、`fallback: true`、`websocket: false`。

## 3. `Service`：无界面的端点

```hola
Service {
    method: "POST"
    path:   "/api/todos/complete"
    auth:   "required"
    args:   "todo-complete-input"

    UpdateObject {
        name: "object.todo"
        object_id: {{ locals.id }}
        value: { done: true }
        into: "row"
    }

    result: {{ locals.row }}
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `method` | ✅ | `GET` / `POST` / `PUT` / `PATCH` / `DELETE`，**显式写** |
| `path` | ✅ | **字符串字面量**，以 `/` 开头，**全局唯一** |
| `auth` | | `"session"`（默认，匿名也允许）/ `"required"`（匿名 → `permission_denied`） |
| `args` | | 请求体的 `Shape` 名；不合法 → 宿主直接返回 `validation` + `details`，**不进命令体** |
| `locals` | | 参数声明与默认值（与 `Action` 一样） |
| 子对象 | ✅ | **命令**，按文档顺序执行（§4） |
| `result` | ✅ | 一个表达式，返回给调用方（与 `Function.result` 同形） |
| `on_error` | | 与其它对象一致（[failure.md](./failure.md) §3） |

### 3.1 地址就是 `path`，没有 `name`

一个端点只有一个地址。HTTP 上它是路由，WS 上它就是协议信封里的 `operation`：

```text
HTTP   POST /api/todos/complete    {"id": "t_1"}
WS     { v: 1, operation: "/api/todos/complete", payload: { "id": "t_1" } }
```

两条都是同一份实现、同一个 `result`。所以不需要 `name`，也不需要维护
`name` ↔ `path` 的映射。

### 3.2 `path` 不支持变量——这是刻意的

```hola
path: "/api/todos/complete"     // ✅ 字面量
path: "/api/todos/:id"          // ❌ 编译期错误
path: "/api/todos/{id}"         // ❌ 编译期错误
```

一旦允许变量，`/api/todos/new` 和 `/api/todos/{id}` 就会同时匹配，于是必须定"谁优先"——
那条规则无论怎么写都是不可见的行为。所以路由表是**精确字符串的查表**：

| 后果 | 说明 |
|---|---|
| 没有顺序、没有优先级 | 匹配是哈希查找，不是线性匹配 |
| 带 id 的请求 | 走 query 或 body：`POST /api/todos/complete?id=…` |
| 将来的变量路由 | 需要先定义"优先级规则"，是另一件事（§8） |

### 3.3 输入从哪来

| `method` | 参数来源 |
|---|---|
| `GET` | query string |
| 其它 | JSON body |

两种来源的键都写进 `locals`，覆盖 `locals:` 里声明的默认值；给了 `args` 就先按
`Shape` 校验一遍。

**没有隐式转换**（[types.md](./types.md) §6）：query string 的值都是字符串，所以 GET 服务
的 `args` 里那些字段应声明为 `string`，或者在命令体里自己 `as int`。

### 3.4 返回与失败

| 情况 | 返回 |
|---|---|
| 成功 | `result` 的值；HTTP 200（`{ v, ok, data }` 信封见 [serve.md](./serve.md) §3） |
| `args` 校验失败 | `validation` + `details`（字段级），**不进命令体** |
| `auth: "required"` 且匿名 | `permission_denied` |
| 命令失败 | 交给 `on_error`；没人接就是失败（[failure.md](./failure.md)） |
| `Assert` 为假 | **不可捕获**，失败报告（500） |

HTTP 状态码由宿主按错误码映射（[failure.md](./failure.md) §9），语言不写状态码。

## 4. 命令体就是子对象

`Service` 的命令体是**子对象**，不是 `steps:` 列表——这是语言的一条通用规则：

> 对象的 child 默认有意义；**child 是什么由对象类型决定**。命令容器的 child 就是命令，
> 按文档顺序执行。

所以没有 `steps:`，也没有 `then:`。child 一律是子对象，写法的例外只剩两处：
`Branch.otherwise` / `Each.alt`（第二条序列只能当属性）、`Function`（只有 `result`）。
`Transaction` **不是**写法例外——它的 child 也是子对象，只是**编译产出**是清单项而不是
调用（[data-objects.md](./data-objects.md) §4.2）。

书写顺序按三段式（[language-spec.md](./language-spec.md) §4.1）：输入属性（`method`/`path`/
`auth`/`args`）→ 子对象 → 输出属性（`result`）。**位置不影响求值时机**。

## 5. WebSocket

打开之后端点在 `/_ho/api/ws`（框架拥有，[serve.md](./serve.md) §1）。连接上只有两种消息：

### 5.1 调用：复用 `Service`

```text
客户端 → 服务端   { v: 1, operation: "/api/todos/complete", payload: {...} }
服务端 → 客户端   { v: 1, ok: true, data: ... }        ← Service 的 result
```

同一个 `path`、同一份 `args`、同一个 `result`，只是传输从 HTTP 换成 WS。`auth` 照旧生效：
握手时宿主解析会话与身份，所以 WS 上的调用同样有 `user` / `session`。

### 5.2 推送：topic

```hola
Service {
    method: "POST"
    path:   "/api/todos/watch"

    Subscribe { topic: {{ "todo." + user.id }} }

    result: {{ "ok" }}
}

// 任何地方：另一个 Service、Action、Page 的 hook
Publish { topic: {{ "todo." + locals.row.owner }}  value: {{ locals.row }} }
```

| 对象 | 属性 | 说明 |
|---|---|---|
| `Subscribe` | `topic` | 把**当前连接**加入该 topic；之后的 `Publish` 都推给它 |
| `Unsubscribe` | `topic` | 离开 topic（连接关闭时自动清） |
| `Publish` | `topic`、`value` | 推给该 topic 的所有连接；`value` 必须可序列化 |

| 方面 | 规定 |
|---|---|
| 推送格式 | `{ v: 1, event: "topic", topic: "…", data: … }` |
| 连接状态 | **不新增容器**：连接属于会话，per-connection 状态放 `Session` |
| 定向推送 | v1 **不支持"只推这一条连接"**：用 topic 命名区分（`todo.<user_id>`） |
| 失败 | `Publish` 的 `value` 不可序列化 → 命令失败；topic 没有订阅者 → 正常（不是失败） |
| 关闭 | 连接关闭 → 订阅清空；`Session` 不受影响 |

## 6. 路由表与编译期检查

```text
/_ho/api/*       框架端点（call、health、ws）—— 框架拥有
/_ho/assets/*    客户端构建产物（CLI 给）
/static/*        Serve.static 的 at
/                Serve.website 的 at
/api/**          Service 的 path —— 应用拥有
```

| 检查 | 结果 |
|---|---|
| `Service.path` 重复 | 编译期错误（报两处位置） |
| `path` 不含 `/` 开头、含 query/fragment、含 `:`/`{}`/`*` | 编译期错误 |
| `path` 或以 `/_ho/`、`/.well-known/` 开头 | 编译期错误 |
| `Serve.*.at` 与某个 `Service.path` 前缀冲突 | 编译期错误 |
| `Serve.*.at` 以 `/_ho/` 开头 | 编译期错误 |
| `from` 越界（`..`）或 `from` 与 `path` 同时出现 | 编译期错误 |
| 站点的 `index.html` 缺失 | **启动期**错误 |
| `method` 不在五个之内 | 编译期错误 |

## 7. 与其它对象的关系

| 对象 | 关系 |
|---|---|
| `Action` | 内部复用（`InvokeAction`）。`Service` 想复用逻辑就 `InvokeAction`，不走网络 |
| `Program` | 控制台程序（CLI）；与 `Serve` / `Service` 无关 |
| `Page` | 第三种对外形态：产出界面，而不是 `result` |
| `Query` / `Aggregate` | `Service` 的数据来源 |
| `Session` / `user` | 每个请求 / 每条连接的上下文；`auth: "required"` 只检查 `user.anonymous` |
| `Validate` | 业务校验写在命令体里；`args` 的 `Shape` 校验由宿主在进入前做 |
| `on_error` / `Assert` | 与其它对象一致 |
| `Fetch` | 出站 HTTP；与 `Service`（入站）方向相反 |

## 8. 不做

| 不做 | 理由 |
|---|---|
| `InvokeService` | 内部复用用 `Action`。`Service` 是对外契约，不是可调用的函数库 |
| 路径变量 / 通配 / 正则路由 | 需要优先级规则，见 §3.2 |
| 中间件 / `guard:` 链 | `auth: "required"` 覆盖大部分；其余用 `Branch` 显式写 |
| per-connection 容器 | 连接属于会话（§5.2） |
| SSE | 与 WS 二选一，先做 WS |
| 定时任务 / 后台作业 | 没有请求，是另一类东西 |
| 虚拟主机（一个 `Serve` 多个 host） | 部署问题 |
| 语言里写 HTTP 状态码 | 宿主按错误码映射（[failure.md](./failure.md) §9） |

## 9. 未定

- **GET 的类型**：query string 都是字符串，`args` 的 `Shape` 不能声明 `int`；要不要允许
  按 `Shape` 解析（会与"无隐式转换"冲突）；
- **多个静态挂载点**：现在每个 `Serve` 只有 `website` 与 `static` 各一个；
- **CORS**：跨源调 `/api/**` 或 `/_ho/api/call` 的声明方式；
- **限流 / 配额**：宿主已有 permits / budget / deadline，是否需要语言层声明；
- **WS 消息大小、心跳、重连**：归宿主与客户端；
- **`Publish` 的作用域**：单进程，还是跨实例（多实例需要外部总线，语言语义不变但要写明）；
- **变量路由**：真需要 `/api/todos/{id}` 时，先定义优先级规则；
- **业务版本**：协议 `v` 管协议，业务版本（`/api/v2/…`）建议直接写进 `path`。

## 10. 相关文档

- [serve.md](./serve.md)：`/_ho/` 保留前缀、端点、SPA fallback
- [session.md](./session.md)：会话、身份、`Logout`
- [query.md](./query.md)：`Query` / `Aggregate`
- [failure.md](./failure.md)：失败、`on_error`、错误码与失败报告
- [modules.md](./modules.md)：应用根（`from` 相对谁）
- [flow.md](./flow.md)：容器与命令体、`Branch` / `Each`
