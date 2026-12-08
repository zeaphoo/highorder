# Hola 网络对象：`Fetch`

> 实现：`crates/hola_http`。约定见 [design.md](./design.md) §3/§4，
> 异步语义见 [vm-async.md](./vm-async.md) §3。

## 1. 一个命令，一次等待

`Fetch` 是 HOLA 里**并发**的唯一样子：N 个请求在**一个命令的 future 内部**
同时进行，语言层只等一次。

```hola
Program {
    Fetch {
        into: "data"
        sources: [
            {
                name: "todos"
                url: "http://api.local/todos"
            }
            {
                name: "user"
                url: "http://api.local/me"
                headers: { Authorization: "Bearer …" }
            }
        ]
    }
    ConsoleOut {
        text: {{ locals.data.todos.body }}
    }
}
```

编译后是 `Call { hash: type_hash(["Fetch"]) }` → `Await` → 写回 `locals.data`。
VM 不知道里面并发了两个请求，也不需要知道（`Inst::Select` 因此不存在，
见 `vm-async.md` §3）。

## 2. 参数

| 属性 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `sources` | list\<object\> | 是 | 至少一项 |
| `into` | string | 否 | 把结果绑定到 `locals.<name>`（与其他命令一致） |
| `timeout_ms` | number | 否 | 单个请求的默认期限，默认 10000 |

`sources[]` 的每一项：

| 属性 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `name` | string | 是 | 结果里的键 |
| `url` | string | 是 | 目前只支持 `http://` |
| `method` | string | 否 | 默认 `GET` |
| `headers` | object | 否 | 值必须是字符串 |
| `body` | string | 否 | 请求体 |
| `timeout_ms` | number | 否 | 覆盖本次请求的期限 |

## 3. 结果

一个对象，键是 `name`：

```hola
locals.data.todos.status   // 200
locals.data.todos.body     // 字符串（UTF-8）
locals.data.user.error     // 连不上时才有
```

**一个源失败不影响其他源**：连不上、超时、非 UTF-8 的响应都会变成该源的
`{ error }`，其余照常返回。理由是文档是渲染描述 ——「侧边栏没加载出来」是页面
该展示的状态，而不是整页失败。想让失败更严厉的程序自己检查 `error`。

**非 2xx 不算失败**：`status` 是值的一部分，`503` 与 `200` 一样是结果。这样
程序可以自己决定重试还是降级。

## 4. 边界（明确不做）

| 项 | 现状 | 理由 |
|---|---|---|
| `https://` | **不支持**，返回明确错误 | `hyper` 的明文连接器不含 TLS；接 TLS 要先决定证书来源（系统根、私有根、是否允许自签），这是依赖与安全决策，不能顺手定 |
| 流式读取 | 不做 | 文档持有的值是完整的；流式要引入第二种字符串/字节类型 |
| 重试 | 不做 | 属于调用方语义，将来可由 `Retry { ... }` 之类的对象表达 |
| 连接池 | 有（`hyper` 内置，每 app 一个 client） | — |

## 5. 与运行时的关系

`Fetch` 用 `HostCtx::future` 交回一个将来才就绪的值（`docs/hola/vm-architecture.md`
§2.5），因此：

- 它**不占用** worker：请求由 `tokio` 的网络驱动推进；
- 执行的**期限**（`AppState.deadline`）到点会 drop 整个 future，`JoinSet` 随之
  取消所有在飞请求；
- 执行的**预算**管的是指令数，与网络等待无关 —— 一个挂在网络上的程序不花指令，
  所以两个界限必须同时存在。
