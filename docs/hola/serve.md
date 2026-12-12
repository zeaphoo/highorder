# 服务：应用怎么被服务，URL 怎么分

应用要占 URL（页面路由、入口 HTML），框架也要占 URL（端点、构建产物）。两者抢同一个
空间，就必须先约定谁占哪一块。本文只定这一件事：**请求进来到谁手里**。

> 状态：**已实现**。`/_ho` 保留前缀、`/_ho/api/call`、`/_ho/api/health`、
> `/_ho/api/ws`、Page、Service、`Serve.website/static`、SPA fallback、缓存头与
> 请求限额都已在 `crates/highorder_core/src/router.rs` 落地。

## 1. 一个保留前缀：`/_ho/`

| 前缀 | 归谁 | 内容 |
|---|---|---|
| `/_ho/...` | **框架** | 端点、构建产物、将来的 WS |
| `/.well-known/...` | 标准 | ACME / mDNS 等；框架不接管，也不许应用当页面用 |
| 其余所有路径 | **应用** | 页面路由、入口 HTML |

```
/_ho/api/call         客户端协议入口（{ v, operation, payload } 信封）
/_ho/api/health       健康检查
/_ho/api/ws           WebSocket（call + topic 推送，[service.md](./service.md) §5）
/_ho/assets/*         客户端构建产物（带内容哈希）

/                     站点入口（Serve.website 的 at）
/static/*             静态目录（Serve.static 的 at）
/api/**               Service 的 path —— 应用拥有（[service.md](./service.md) §3）
/inbox                应用页面路由（Page.route）
/anything/missed      SPA fallback：返回入口 HTML
```

为什么短名是 `ho`：仓库里已经是 `--ho-*`（CSS token）、`ho-app` / `ho-badge`（类名）、
`<highorder-app>`（元素）。`/_ho/` 与它们一致，不需要再记一个词。

为什么不用 `/_hoapi/`：把一个分区名（`api`）写进了前缀。将来 `/_ho/assets/`、
`/_ho/ws` 出现时，这个名字就错了；而"框架拥有的一切"本来就该只有一个前缀。

## 2. 硬性规则（不是"运行时谁优先"）

| 规则 | 理由 |
|---|---|
| `Page.route` 以 `/_ho/` 开头 → **编译期错误** | 路由表必须静态可查。允许运行时抢占，会出现"同一份 `.hola` 换个部署就变了" |
| `Page.route` 以 `/.well-known/` 开头 → 编译期错误 | 同上，那是标准保留的 |
| `Serve.static.at` / `Serve.website.at` 以 `/_ho/` 开头 → 编译期错误 | 保留区不许被应用占用（[service.md](./service.md) §2） |
| 构建产物（`--assets`）里出现 `/_ho/...` → 构建期错误 | 构建产物自己的文件也不许塞进保留区 |
| 未匹配的 `/_ho/*` → **JSON 404**，不落到 SPA | 页面 fallback 不能吞掉端点拼错；现在的 `api_not_found` 就是这个行为，保留 |
| 只认小写 `/_ho/` | `/​_HO/` 不匹配、`/_ho`（不带斜杠）也是 404，**不做重定向**（避免一个路径两种行为） |
| 前缀相对于**应用 base** | 挂在 `/shop/` 下时是 `/shop/_ho/...`；应用/语言层不感知 base，由客户端 `endpoint` 决定（`<highorder-app endpoint="/shop">`） |

## 3. 端点

| 端点 | 方法 | 说明 |
|---|---|---|
| `/_ho/api/call` | POST | **信封入口**：`{ v: 1, operation, payload }` → `{ v: 1, ok, data }` 或 `{ v: 1, ok: false, error: { code, message } }`（`packages/webclient-core/src/protocol.js`）。`Service` 与协议操作（`hello`）走这里；**`Page` 不走** —— 页面就是自己的 URL（[page.md](./page.md) §1） |
| `/_ho/api/ws` | GET | WebSocket 升级；连接上是"call + reply"与"topic 推送"（[service.md](./service.md) §5） |
| `/_ho/api/health` | GET | `{ status: "ok" }`；负载均衡与探活用 |

**应用的 `Service` 有自己的路由**：`method` + `path` 直接对外（REST 风格），同时也能通过
`/_ho/api/call` 或 WS 用同一个 `path` 当 `operation` 调。一份实现，三种入口
（[service.md](./service.md) §3.1）。

**路径不带版本号**：版本在信封的 `v` 字段里（`PROTOCOL_VERSION = 1`）。路径再放一个
`/v1` 就是同一件事写两遍，而且会出现"路径说 v1、信封说 v2"这种自相矛盾的状态。
不兼容时改信封的 `v`，路径不动。

一次执行的三道限制不变：**permits**（同时跑几个）、**budget**（指令数，确定性）、
**deadline**（墙钟）（`router.rs` 文件头已经写清这三者为什么是三件事）。

客户端要跟着改的常量：`DEFAULT_CALL_PATH` 从 `/api/v1/call` 变成 `/_ho/api/call`（只有
`Service`/协议操作用它，**页面不用**，[page.md](./page.md) §1）；客户端构建的 `base` 从
`/assets/` 变成 `/_ho/assets/`。

服务端要跟着改的：`POST /run` 改名到 `/_ho/api/call`（同一件事，路径对齐），
`/health` 移到 `/_ho/api/health`。

## 3.1 现状

| 请求 | 行为 |
|---|---|
| `GET /health`、`/_ho/api/health` | `{ "status": "ok" }` |
| `POST /_ho/api/call` | `{ v, operation, payload }` → `{ v, ok, data }` / 错误信封 |
| `POST /run` | 兼容入口，执行配置的 `Program` |
| `GET /inbox`（`Accept: text/html`） | 有 `Page` 时返回入口 HTML；否则 SPA/JSON |
| `GET /inbox`（`Accept: application/json`） | 执行 `Page`，返回渲染树 |
| `POST /inbox` | 执行 Page `events`，返回新树 + `effects` |
| `Service` 的 method + path | 直接执行；`auth: "required"` 检查身份 |
| `/_ho/api/ws` | WebSocket call/reply + topic 推送（`Serve.websocket: true`） |
| 未知 `/_ho/*`、`/api/*` | JSON 404，不落 SPA |
| 深链接 | SPA fallback 返回 `index.html`（`fallback: false` 时 404） |

## 3.2 请求加固

| 防线 | 默认 | 配置 |
|---|---|---|
| 请求体上限 | 1 MiB | `--max-body` |
| Header 总字节 | 32 KiB | `--max-header` |
| Header 数量 | 100 | `--max-headers` |
| 跨源请求 | 仅同源；浏览器 `Origin`/`Sec-Fetch-Site` 不符即 403 | `--allow-origin https://…`（可重复） |
| 身份头信任 | 需要 `X-HighOrder-Auth` 时才信任 | `--auth-token TOKEN` |
| 登出吊销 | `Logout` 后同一身份保持匿名；新登录带 `X-HighOrder-Login: 1` 清除 | 固定行为 |
| 静态路径 | 拒绝 `..`、编码后的 `..`、反斜杠、NUL | 固定行为 |
| 响应头 | `nosniff`、`Referrer-Policy: same-origin`、`X-Frame-Options: DENY` | 固定行为 |
| 错误泄露 | 宿主错误只返回 `internal host failure`，源码位置只保留文件名 | 固定行为 |
| Store 不可用 | 读取/保存失败返回 500 `store_unavailable`，不会被当成空库 | 固定行为 |
| 并发 | 每个执行取 permit，超限 429 | `AppState::with_concurrency` |

CORS 默认关闭是设计选择：页面与 API 同源。确实需要跨源调用时，显式
`--allow-origin`，客户端仍需处理 preflight；凭据请求带
`Access-Control-Allow-Credentials: true`。

## 4. 为什么应用占顶层、框架占前缀

反过来（框架占顶层、应用挂在前缀下，比如 `/app/inbox`）会带来两个问题：

- 每个应用的 URL 都多一段与业务无关的前缀，页面路由与外部链接都得带它；
- 代理/重写规则要区分"应用的两层"，而框架只有一层。

所以：**应用的是"普通 URL"，框架的是"带下划线前缀的 URL"**。这也是 `_next`、
`_app`、`_blazor` 的选择，代价相同、收益相同。

## 5. 与语言层的关系

这一层只影响两处语言可见的东西：

| 位置 | 影响 |
|---|---|
| `Page.route` | 不能以 `/_ho/` 或 `/.well-known/` 开头（编译期检查）；**它就是 HTTP 路径**（[page.md](./page.md)） |
| `Link.target_url` / `MenuItem.route` / `RouteTo.route` | 同样不能指向保留区（编译期检查，能静态判定的部分） |

其余全部在服务端与客户端：路由表、fallback、资源投递。**语言不出现 URL 前缀常量**——
应用侧写 `route: "/inbox"`，不需要知道 `/_ho/` 存在。

## 6. 要补的测试

仓库的规矩是"语法必须有可执行用例"，URL 空间同样该有，目前一条都没有：

| 用例 | 期望 |
|---|---|
| `GET /_ho/api/health` | 200 JSON |
| `GET /_ho` / `GET /_HO/api/health` | 404（不重定向、不落到 index） |
| `GET /_ho/nope` | 404 JSON（不是入口 HTML） |
| `GET /inbox` | 入口 HTML（SPA fallback） |
| `GET /_ho/assets/app.<hash>.js` | 200，正确 content-type |
| `Page { route: "/_ho/x" }` | 编译期错误 |
| `POST /_ho/api/call` 带坏信封 | 200 + `{ ok: false, error: { code } }`（协议错误是结果，不是 500） |

## 7. 相关文档

- [modules.md](./modules.md)：一次编译的输入集合、命令行
- [spec-status.md](./spec-status.md) §3：服务端现状
- `docs/webclient.md`：客户端结构、主题、嵌入
- `packages/webclient-core/src/protocol.js`：`{ v, operation, payload }` 信封
