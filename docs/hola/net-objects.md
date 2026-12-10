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

一个对象，键是 `name`。每个条目只有四种形状：

| 情况 | 条目 |
|---|---|
| 传输失败（连不上、超时、非 UTF-8） | `{ error }` |
| 收到响应 | `{ status, body }` |
| `as: "json"` 但响应体不是 JSON | `{ status, error }` |

```hola
locals.data.todos.status   // 200
locals.data.todos.body     // 字符串；as: "json" 时是对象/列表/数字/true/null
locals.data.user.error     // 失败时才有
```

**一个源失败不影响其他源**：理由是文档是渲染描述 ——「侧边栏没加载出来」是页面
该展示的状态，而不是整页失败。想让失败更严厉的程序自己检查 `error`。

**非 2xx 不算失败**：`status` 是值的一部分，`503` 与 `200` 一样是结果。这样
程序可以自己决定重试还是降级。

### JSON

`as: "json"` 把响应体解析成**普通的 HOLA 值**，不是第二种字符串：

```hola
Fetch {
    into: "data"
    sources: [
        {
            name: "user"
            url: "https://api.local/me"
            as: "json"
        }
    ]
}
ConsoleOut {
    text: {{ data.user.body.name }}
}
```

- 对象 → `Object`（`body.user.name`）
- 数组 → `Vec`（`body.ids[1]`）
- 数字 → 整数（放不进 `i64` 的 → `bigint`）；带小数点或指数的 → `decimal`，按 JSON
  文本精确解析，保 scale（[types.md](./types.md) §9.2）
- `null` → `null`，与「字段缺失」读到的一样，所以 `??` 之类的兜底对两者都成立

## 4. 传输与信任

- **TLS**：`rustls`（`ring` 后端）。
- **信任库**：**系统证书库**（`rustls-native-certs`）。运维装的 CA 就生效，
  不把信任锚钉死在某次编译的快照里。
- **自签证书**：拒绝。`rustls` 只接受能链到信任锚、且 SAN 匹配域名的证书，
  代码里**故意没有**自定义 `ServerCertVerifier` 的入口 —— 那正是「先关掉证书
  校验再说」进生产的入口。
- **连接池**：有（`hyper` 内置，每 app 一个 client）。

## 5. 边界与未来增强

已做：并发、每源超时、请求头/体、JSON。**刻意留白的**（都属于「以后加在
`Fetch` 或它的兄弟对象上」，不影响 VM）：

| 方向 | 可能的形状 | 备注 |
|---|---|---|
| 更多读取方式 | `as: "bytes"`、`as: "lines"` | 需要给 `Value` 增加字节类型，先不做 |
| 取子结构 | `select: "data.items"` | 省一次 `body.xxx` 的书写，纯糖 |
| 重试与退避 | `retry: { times: 2 backoff_ms: 200 }` | 每源的策略，独立于并发 |
| 并发上限 | `max_concurrent: 4` | 现在是全量并发（受 `JoinSet` 与执行期限约束） |
| 响应头 | 条目里加 `headers` | 需要决定 `Value` 里怎么表示多值头 |
| 流式 | 不打算做 | 文档持有的值是完整的 |
| 缓存 / ETag | 待议 | 属于平台能力，不是语言能力 |

## 5. 与运行时的关系

`Fetch` 用 `HostCtx::future` 交回一个将来才就绪的值（`docs/hola/vm-architecture.md`
§2.5），因此：

- 它**不占用** worker：请求由 `tokio` 的网络驱动推进；
- 执行的**期限**（`AppState.deadline`）到点会 drop 整个 future，`JoinSet` 随之
  取消所有在飞请求；
- 执行的**预算**管的是指令数，与网络等待无关 —— 一个挂在网络上的程序不花指令，
  所以两个界限必须同时存在。
