# 桌面外壳：同一套参数，换输出位置

> 状态：**设计 + M0–M4 已落地**。本文只定一件事：**同一个输入、同一组参数，输出落在哪里**。
> 终端是 `crates/highorder` 的事，窗口是本文的事，中间那套"这段输入该怎么跑"只能有一份。
>
> 已实现：M0（`ServeHandle` / `serve_with` / `describe`，端口回传 + 关窗即停）、
> M1（`highorder_cli` 抽取、Run 窗口的流式控制台与 stdin、Build/Migrate 任务窗口、
> 错误窗口）、M2（Launcher：原生选择器 + 拖拽 + 最近打开 + `describe` 清单 + 会话面板）、
> M3（`--watch` 重跑/重启、Run 窗口的 Stop/Rerun、Serve 会话默认落盘）、
> M4（web 客户端进 bundle resource、`scripts/desktop-build.sh`、`scripts/desktop-smoke.sh`、
> CI 的 desktop job）。未做：签名/公证与商店分发（发布流程，不是代码）。

## 0. 目标

```
highorder app.hola                 → 终端里出控制台输出
highorder-desktop app.hola         → 窗口里出控制台输出（同一份输出）

highorder app.hola --serve         → 终端 + 浏览器自己打开 8080
highorder-desktop app.hola --serve → 窗口本身就是那个 8080

highorder-desktop                  → 先弹一个"选什么跑"的窗口
```

三句话概括方案：

1. **命令行参数不复制**：把 `crates/highorder/src/main.rs` 里的 `Cli` / `Command` /
   模式判定抽成 `highorder_cli`，两个二进制用同一份 clap 定义。参数、默认值、错误文案、
   判定顺序因此不可能漂移。
2. **进程内嵌优先**：桌面程序直接链接 `highorder_core`，`Program` 用注入的
   `Console` 实现把文本变成窗口事件，应用用 `serve_with(listener, shutdown)` 在窗口
   里起一个本地 HTTP 服务。sidecar（`Command::new("highorder")`）只作为兜底 feature。
3. **无参时多一层 Launcher**：Tauri 自带的前端负责"选文件 / 选目录"，选中后先编译一次、
   把 `Program` / `Page` / `Service` 列出来，用户点哪个就跑哪个。M1 的窗口页还是纯静态
   HTML（`crates/highorder_desktop/ui/`，没有打包器）；选文件要接 `tauri-plugin-dialog`，
   那时才需要 `apps/desktop` 这个真正的应用目录（M2）。

## 1. 参数 → 形态（和 CLI 同一张表）

| argv | CLI（今天） | 桌面 |
|---|---|---|
| 无 | `serve`，不加载应用，`/health` | **Launcher 窗口**（Tauri 自带前端，不经 highorder 服务器） |
| `app.hola`（只有 `Program`） | 控制台运行，退出码透传 | **Run 窗口**：流式输出 + 退出码 + Stop/Rerun |
| `app.hola --program main` | 同上，指定入口 | 同上，标题带入口名 |
| `app.hola --serve` | HTTP 服务（默认 8080） | **Serve 窗口**：webview 直接加载 `http://127.0.0.1:<port>/` |
| `app.hola`（含 `Page`/`Service`/`Serve`） | 报 `Application`，回退 serve | 同一条回退：Serve 窗口 |
| `dir/` | 同文件规则，作用于目录内全部 `.hola` | 同一条规则：目录里恰好一个 Program → Run；多个 → `error` 窗口让用户加 `--program`；只有应用 → Serve。**挑入口是 Launcher 的事**（§3.5），不是偷偷猜 |
| `app.hola --watch` | 重跑 / 重启 | 同一窗口重跑（Program）或重启服务并重新加载（应用），沿用 core 的 250ms 指纹轮询（§4） |
| `build` / `migrate` | 一次性任务 | **任务窗口**：输出 + 退出码 |
| `--assets` `--store` `--session` `--session-store` `--host` `--port` `--log` `--max-*` `--allow-origin` `--auth-token` `--cookie-secure` | 原样生效 | 原样生效（`--assets` 未给时用包内资源，§6；`--store` / `--session-store` 的扩展名决定 JSON 还是 SQLite，§3.4） |

不变的判定顺序（`decide()` 只有一份）：

```
--program  >  input 能否 console run  >  --serve  >  无 input = serve(empty)
运行时报 Application  → 改用 serve（CLI 现在就是这么回退的）
```

## 2. 新增 crate：`highorder_cli`

```rust
// crates/highorder_cli/src/lib.rs
pub use clap::{Parser, Subcommand};   // 宿主用同一份 clap 解析
pub struct Cli { /* 从 main.rs 原样搬过来 */ }

pub enum Mode<'a> {
    Run { input: &'a Path, program: Option<&'a str>, watch: bool },
    Serve { input: Option<&'a Path>, watch: bool },   // input: None = 空服务/Launcher
    Build { input: &'a Path, output: Option<&'a Path> },
    Migrate { file: &'a Path, store: &'a Path },
}

pub fn decide(cli: &Cli) -> Result<Mode<'_>, String>;     // 用法错误 = 字符串，两个宿主同文案
pub fn run_options(cli: &Cli) -> Option<RunOptions<'_>>;  // 只有 Mode::Run 才有
pub fn server_config(cli: &Cli) -> ServerConfig;          // 每个开关只在这里映射一次
pub async fn migrate(file: &Path, store: &Path) -> Result<String, String>;
pub fn build(input: &Path, output: Option<&Path>) -> Result<String, String>;

impl Cli {
    /// 同一份定义、另一个程序名与端口默认值（桌面用 0 = 系统分配）。
    pub fn parse_argv(name: &'static str, port_default: u16) -> Self;
    pub fn try_parse_argv_from(..) -> Result<Self, clap::Error>;  // 可测的那一半
}
```

- `crates/highorder/src/main.rs` 只留 dispatch：`decide()` 之后调 `run_file` / `serve` /
  子命令，和今天逐字一致。
- `crates/highorder_desktop` 复用同一个 `Cli`：`highorder-desktop` 后面接的东西和
  `highorder` 完全同构，包括"`--program` 不能和 `--serve` 同用"这类 usage 错误。
- 桌面专属参数（窗口尺寸、`--no-window` 等）在桌面 crate 里用
  `#[command(flatten)] desktop: DesktopArgs` 追加，且只在桌面二进制存在——不会污染 CLI。
  到现在为止**还没有**任何桌面专属参数：`--port` 的默认值差异用
  `ValueSource` 事后修正（`--port 8080` 在桌面也是 8080），不是第二份定义。
- 每个窗口都能显示并复制"等价命令"（如 `highorder app.hola --program inbox`），
  用户可以把窗口里的会话搬到终端复现。

## 3. 进程模型：内嵌库，sidecar 兜底

| | A. 内嵌 `highorder_core` | B. sidecar 子进程 |
|---|---|---|
| 分发 | 单个二进制 | 二进制 + `highorder` |
| 输出 | `Console` 注入，直接变事件 | 管道解析，`\r`/缓冲/编码要考虑 |
| 端口 | 自己 bind，`local_addr()` 直接可读 | 解析 stderr 日志或预先占端口 |
| 关停 | `oneshot` 取消，立即优雅退出 | kill 子进程（正在写 store 时有风险） |
| 崩溃半径 | 与 UI 同进程 | 隔离 |
| 热重载 | 自己重建 state | 已有 `--watch` |

**选 A 作为默认**：核心已经 hardened（`Limits` + `CancelFlag`），而 sidecar 的那些
"要解析人看的日志"的成本是长期的。B 保留为 `--spawn` / feature，作为出问题时的逃生门；
`build` / `migrate` 一律走库（本来就是一次性调用，不需要进程）。

内嵌需要 `highorder_core` 补三个缺口，都很小：

### 3.1 服务句柄：端口回传 + 可控关停

今天 `serve()` 自己 `TcpListener::bind`，端口只写进 `tracing`；`shutdown_signal()` 只认
ctrl-c。桌面要"我知道我起在哪个端口"和"这个窗口关掉就停"。

```rust
pub struct ServeHandle { /* addr + JoinHandle */ }

impl ServeHandle {
    pub fn addr(&self) -> SocketAddr;
    /// 本机浏览器能打开的 URL；绑 `0.0.0.0` / `::` 时回 127.0.0.1 / [::1]。
    pub fn url(&self) -> String;
    pub fn is_finished(&self) -> bool;
    pub async fn join(self) -> anyhow::Result<()>;
}

/// `listener: Some(..)` = 调用方已经绑好（桌面先绑 0 再开窗）；
/// `None` = 沿用 CLI 的"编译成功后再绑"，坏输入不占端口。
/// `shutdown` 收到信号或**被 drop** 都会优雅关停。
pub async fn serve_with(
    config: ServerConfig,
    listener: Option<tokio::net::TcpListener>,
    shutdown: tokio::sync::oneshot::Receiver<()>,
) -> anyhow::Result<ServeHandle>;

/// 旧入口 = bind + ctrl_c + serve_with().join()，行为不变。
pub async fn serve(config: ServerConfig) -> anyhow::Result<()>;
```

- 不引入 `tokio_util`：`oneshot::Receiver` 已经够表达"这个会话结束"。
- `addr` 用 `listener.local_addr()`，`--port 0` 因此成为"让系统分配"，桌面默认走这个。
- 现有 `serve()` 的 store 锁、assets 校验、`assemble` 全部留在 `serve_with` 里，CLI 与
  桌面走同一条装配路径；`listener` 为什么是 `Option`：CLI 必须在装配成功后才绑端口，
  而桌面必须先拿到端口才能建窗口，两个顺序都要保留。
- **Tauri 的坑（已踩）**：`App::run` 在退出时直接 `std::process::exit`，写在它后面的清理
  永远不执行。桌面用 `run_return`，拿到退出码后先 `serve_with` 的 stop + join，再
  `process::exit`。否则"关窗即停"只靠 OS 回收端口，store/会话没有优雅收尾的机会。

### 3.2 控制台注入：`EventConsole`

`run_file_with_console(options, Shared<C: Console>)` 已经存在，桌面只需要实现
`hola_system::Console`：

```rust
// crates/highorder_desktop/src/console.rs
pub trait Sink: Send + Sync {
    fn output(&self, text: &str);   // → Tauri event "console://out"
    fn wanting_input(&self);        // → Tauri event "console://input"
}

pub struct EventConsole {
    sink: Arc<dyn Sink>,                    // 窗口实现它；单测里是 Recorder
    lines: Mutex<mpsc::Receiver<String>>,   // ← IPC 命令 console_input
}

impl Console for EventConsole {
    fn write(&mut self, text: &str) -> io::Result<()> { /* 不缓冲不换行，直接给 sink */ }
    fn read_line(&mut self) -> io::Result<Option<String>> { /* 先 wanting_input，再阻塞收一行 */ }
}
```

`read_line` 是同步阻塞的，但 VM 本来就把 console 读放在阻塞线程上（见
`docs/hola/vm-async.md`），所以这里阻塞是正确语义，不需要 async 化。sender 被 drop
（窗口没了）读作 EOF，和终端 Ctrl-D 一样，不是错误。

**迟到的页面不能丢行**：Program 可能在 webview 加载完之前就打印完并退出。所以 transcript
是带序号的（`Chunk { seq, text }`），页面先 `listen`，再 `invoke("console_snapshot")` 拿
历史，按 `seq` 去重——事件丢失或重复都不会让窗口少一行/多一行。窗口标题同步显示
`starting / running / done / exit N / failed`，Serve 窗口没有别的 chrome。

### 3.3 输入描述：给 Launcher 一张清单

选择文件/目录之后，Launcher 必须先知道里面有什么，否则无法"通过网页选程序"。

```rust
pub struct InputSummary {
    pub input: PathBuf,
    pub is_directory: bool,
    pub programs: Vec<ProgramSummary>,         // name, named（无名 Program 也能表达）
    pub pages: Vec<PageSummary>,               // name, route
    pub services: Vec<ServiceSummary>,         // method, path
    pub serve: Option<ServeSummary>,           // website / static / websocket
    pub migrations: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn describe(input: &Path) -> Result<InputSummary, String>;

impl InputSummary {
    pub fn runnable(&self) -> bool;            // 有用户 Program
    pub fn servable(&self) -> bool;            // 有 Page / Service / Serve
    pub fn default_program(&self) -> Option<&str>; // 恰好一个具名 Program 时给出 --program 值
    pub fn default_mode(&self) -> Option<InputMode>; // Serve 优先，与 CLI 的判定一致
}
```

实现就是 `load_compiled(input, &standard())` 之后读 `CompiledFile`：
`programs` 过滤掉 `is_synthetic()`（`docs/hola/*` 里已经在用这个判据），
`has_user_program()` / `has_application()` 决定默认按钮是 Run 还是 Serve。
多入口时 Launcher 列出名字，选中后就是 `--program NAME`；一个**无名** Program 给出
`named: false`，Launcher 由此知道该用"不带 `--program`"的命令行。
`describe` 是纯读：不 bind、不执行、不写 store，所以 Launcher 可以在用户点选之前
放心调用它。

### 3.5 Launcher：一个路径就是一个子进程

「在网页里选」最终只产出一个东西：**路径**。拿到路径之后，Launcher 不在自己进程里
开第二个会话，而是 `current_exe()` + 与 CLI 完全相同的 argv：

```rust
// crates/highorder_desktop/src/launcher.rs
let choice = Choice::run(input, None);      // [INPUT]
let choice = Choice::run(input, Some(name)); // [INPUT, "--program", NAME]
let choice = Choice::serve(input);           // [INPUT, "--serve"]
std::process::Command::new(std::env::current_exe()?).args(choice.argv()).spawn()?;
```

这样得到的三个性质，比"一个进程里开多个会话"划算：

| 性质 | 为什么 |
|---|---|
| **零第二套启动逻辑** | 子进程走的就是 `Cli::parse_argv` + `launch::plan`，和终端里手敲一遍完全一样；Launcher 只负责传 argv |
| **崩溃/`StoreLock` 半径** | 每个会话一个进程，`--store` 文件锁本来就是按进程的；一个窗口卡死或崩掉不影响其它窗口 |
| **关窗即结算** | 子进程的窗口关掉，它自己优雅停服并退出；Launcher 只是 `try_wait` 到退出码 |

代价写在这里：**会话面板只能看见自己进程的子进程**。Launcher 关掉以后，它启动的窗口
继续活着（它们是独立进程），但面板没了——这是有意的（关掉选择器不该杀掉用户正在看的
窗口）。等 M3 要做"重启/重连历史会话"时，再把子进程换成带 IPC 的常驻 supervisor，那时
面板才可能跨进程。

数据来源有两条，产出同一种 `InputSummary`：

| 入口 | 实现 | 权限 |
|---|---|---|
| 原生选择器 | `tauri-plugin-dialog`：`pick_file`(filter `hola`/`hob`) / `pick_folder`，返回真实路径 | `dialog:allow-open`，只给 `launcher` 窗口 |
| 拖拽 | Rust 侧 `WindowEvent::DragDrop(DragDropEvent::Drop { paths })`，取第一个路径 | 无需权限 |
| 手动输入 | 页面里的路径输入框（粘贴一个路径，或拖拽失败时的兜底） | — |

最近打开落 `<app_data>/desktop.sqlite`（`crates/highorder_desktop/src/recents.rs`）：
`recents(path PRIMARY KEY, kind, opened_at)`，重开只更新时间不重复插入，选择器从
`last_directory()` 开始。它**不是**语言的 `session` 或 `Store`，不参与 `--store`。


### 3.4 持久化：SQLite 优先，路径决定后端

两个快照都跟路径走，规则只有一条（和 `store::backend_for` 一致）：

| `--store` / `--session-store` 的扩展名 | 后端 |
|---|---|
| `.sqlite` / `.sqlite3` / `.db` | SQLite（WAL + 单事务写入） |
| 其他 / 未给 | JSON（原子替换）或纯内存 |

- **Store**：`SqliteStore` 已在（`--store data.sqlite` 早已生效）。
- **会话表**：新增 `SqliteSessionBackend`，`--session-store sessions.sqlite` 即生效
  （已实现，`crates/highorder_core/src/sessions.rs`）。`SessionBackend` trait 不变，
  `server.rs` 改一行 `sessions::backend_for(path)`，CLI 的 `--session-store sessions.json`
  行为一字不变。表 `highorder_sessions`（`id` / `identity` / `data` 三列），`load` 全表，
  `save` 一个事务内整表替换——与 trait 契约一致，但不再每写一个会话就重写整份 JSON。
- **桌面默认**：Serve 会话用 `<app_data>/sessions/<pid>/{store,sessions}.sqlite`
  （pid 而不是窗口 label：从 Launcher 启动的每个会话都是独立进程，label 会重名）。
  **Run 会话不默认写盘**：一次执行没有值得留下的状态，默认给文件只会让
  `highorder-desktop hello.hola` 在磁盘上留一堆空库；要持久化就显式 `--store`。
  这是 M3 拍板的，§10 不再留作待定。
- **桌面自己的簿记**（最近打开、窗口几何、会话列表）另存
  `<app_data>/desktop.sqlite`，与语言的 `session` / `Store` 无关，也不出现在 `--store` 里。

`StoreLock` 是文件锁（`crates/highorder_core/src/store.rs`），对 SQLite 同样适用
（lock 是 sidecar `<path>.lock`，不依赖 inode 替换）。所以：

- 每个会话默认独立路径，不会互相锁死。
- 用户显式给了 `--store` / `--session-store` 时按原语义共享；第二个会话拿不到锁就
  明确提示"该文件已被另一个窗口占用"，不静默降级成内存。
- SQLite 自己也有 busy 处理（`busy_timeout` 5s），但**跨窗口互斥仍由 `StoreLock` 决定**：
  两个窗口写同一个 db 在 SQLite 层面是安全的，在 `Store` 语义层面不是（整表快照会互相
  覆盖），所以锁不能省。

## 4. 窗口与会话

一次启动 = 一个会话 = **一个窗口**（已拍板）。没有标签页：多标签要自己画 tab、要把多个
webview 的层级和主题隔开，而操作系统本来就在管多窗口。

窗口 label 就是会话 id（`session-1`；Launcher 是 `launcher`），所以"关掉窗口"和
"结束会话"是同一件事。**会话面板挂在 Launcher 窗口**：它列出自己启动的子进程、状态、
停止按钮与等价命令行（§3.5 说明了它只覆盖自己进程的子进程）。

| 窗口 | 内容 | 附加 UI |
|---|---|---|
| `launcher` | 路径输入、选择文件/目录、最近打开、`InputSummary` 清单（Programs/Pages/Services/Serve + warnings）、会话面板 | 每个 Program 一个「运行」，应用输入一个「作为应用打开」，等价命令行；会话行显示 running/exit N/stopped 与「停止」 |
| `run-N` | 等宽只读输出区 + 状态条（running / exit N）+ 输入行（M1 已有，缺 Stop/Rerun） | 顶部状态条：Stop、Rerun、Watch（M3） |
| `serve-N` | webview 直接加载 `http://127.0.0.1:<port>/` | **不放工具栏**：应用自己的 chrome 在网页里，两套工具栏必然打架；控制留在 launcher 的会话列表 |
| `task-N` | `build` / `migrate` 的输出 + 退出码（M1 已有） | 同 run |
| `error` | 用法错误、编译错误、端口被占（M1 已有） | 只有一段文本 + 退出码；**不再写 stderr 就消失** |

为什么 Serve 窗口不做地址栏：它加载的是"应用本身"（`Serve.website` 或 webapp），
不是浏览器。URL 进标题栏 + 托盘菜单即可；"在系统浏览器打开"按钮在会话列表里。

**已知路由交互**：Serve 窗口永远加载 `ServeHandle::url()`，也就是 `/`。如果输入里有一个
`Page` 的 `route` 就是 `/`，按 `serve.md` §2 的路由规则它**遮挡**了内置客户端，窗口里就是
那段渲染协议的 JSON（白底文本）。这不是桌面能修的：应用占了 `/`，客户端就没有 `/` 了。
Launcher 的清单会把这个路由列出来，用户一眼能看到该改 `route` 还是加 `Serve.website`。

Run 窗口先用 `<pre>` + 增量事件（低风险、零依赖）；若之后要 ANSI 颜色，再换 xterm.js，
**事件源不变**（`console://out` 是文本流，不是"终端"）。输入行只在程序真的调用
`read_line` 时出现（`console://input` / snapshot.wanting_input），避免"看起来能输入其实
没用"——M1 已经这样实现，`console.html` 的 `form[hidden]` 不能靠 `display:flex` 覆盖。

### 4.1 `--watch`、Stop 与 Rerun

监听只有一份：`highorder_core::source::wait_for_change`（250ms 指纹轮询），CLI 的
`--watch` 和窗口的 watch 会话调的是同一个函数。桌面的差别只在"醒来之后做什么"：

| 模式 | 醒来之后 |
|---|---|
| Run | 在同一窗口重新执行，先写一行 `── re-running ──` 分隔（transcript 保留历史）；输入通道与 cancel flag 每次都是新的 |
| Serve | 停掉旧服务器（`ServeState::stop` + `join`）→ 重新装配 → 新端口 → `window.navigate(url)` 重新加载；显式 `--port` 时端口不变 |

控制语义（Run 窗口，只对 `kind == run` 显示按钮）：

| 按钮 | 行为 |
|---|---|
| 停止 | 取消**这一次**运行：`CancelFlag` + 丢弃 stdin（让阻塞的 `read_line` 看到 EOF，和终端 Ctrl-D 一样）。会话还在，可以 Rerun；watch 会暂时停掉，避免"刚停就被下一次改动拉起来" |
| 重新运行 | 再跑一次；重新打开 watch（如果这次会话本来带 `--watch`） |
| 关窗 | 结束会话：取消当前运行、停服务器、退出进程 |

Run 窗口的状态机、按钮可用性和"这次运行结束但还会再来"的区分，都在页面上：
事件是 `console://run`（开始）、`console://out`（文本）、`console://exit`
（`{ code, message, watching }`）。`watching: true` 表示会话仍在监听，页面因此显示
`WATCHING` 而不是 `DONE`。transcript 仍带 `seq`，所以重跑与页面迟到都不会缺行/重复行。

## 5. 端口

| 场景 | 行为 |
|---|---|
| 桌面缺省（无 `--port`） | `bind 127.0.0.1:0`，用系统分配端口；URL 回填到标题 |
| 显式 `--port 8080` | 遵守；被占用 → 与 CLI 同样的错误，在窗口里显示 |
| `--watch` 的重启 | 默认端口会变（重新 bind 0），窗口 `navigate` 到新 URL；显式 `--port` 时端口不变 |
| `--host 0.0.0.0` | 允许，但窗口标题与实际 URL 提醒"本机以外可访问"；默认 `127.0.0.1` |

## 6. 打包：web 客户端从哪来

- `apps/webapp/dist` 以 **Tauri resource** 的形式进安装包：
  `"resources": { "../../apps/webapp/dist": "webapp" }`，安装后是 `<资源目录>/webapp/`。
  运行时用 `app.path().resolve("webapp", BaseDirectory::Resource)` 拿到它，作为
  `ServerConfig::with_assets(...)` 传给服务器。
- 不改 `with_assets` 的"目录契约"（写进 `include_dir` 是另一件事：`router` 用
  `ServeDir`，文件系统语义要保留）。
- 三个来源有明确优先级（`crates/highorder_desktop/src/assets.rs`，有单测）：

  | 来源 | 什么时候用 |
  |---|---|
  | `HIGHORDER_ASSETS` | 用别处构建的客户端（CI、换皮、演示） |
  | `resources/webapp` | 安装后的正式形态 |
  | `apps/webapp/dist` | `cargo run -p highorder_desktop` 的开发形态 |

  没有 `index.html` 的目录会被跳过：把服务器指向半个构建产物，只会得到一扇只能 404 的窗。
- `scripts/desktop-build.sh`：先 `pnpm build:webapp`，再 `cargo tauri build`；
  没装 `cargo-tauri` 时退化成 `cargo build --release` 并直说"只有二进制、没有安装包"。
  `--no-bundle` 显式只要二进制。构建顺序是硬要求——`tauri.conf.json` 的 resources
  指向 `../../apps/webapp/dist`，`dist` 不存在时构建**直接失败**（比打出一个空窗口好）。
- 图标：`icons/icon.png` 是源，`32x32`/`128x128` 给 Linux，`icon.ico` 给 Windows；
  macOS 的 `.icns` 属于发布流程（需要 macOS 工具链），不在仓库里造。

**产物（本机实测，`cargo-tauri 2.12.4`）**：

```text
target/release/bundle/deb/HighOrder_0.1.0_amd64.deb            8.5 MiB
target/release/bundle/rpm/HighOrder-0.1.0-1.x86_64.rpm         8.5 MiB
target/release/bundle/appimage/HighOrder_0.1.0_amd64.AppImage  92 MiB
```

deb 的布局就是 resolution 表里说的那份资源：

```text
usr/bin/highorder-desktop
usr/lib/HighOrder/webapp/index.html
usr/lib/HighOrder/webapp/assets/…
usr/share/applications/HighOrder.desktop
usr/share/icons/hicolor/32x32/apps/highorder-desktop.png
```

把 deb 解开、直接用里面的二进制起一个 Serve 会话，日志是
`serving the web client … assets=…/usr/lib/HighOrder/webapp`，`/` 与 `/inbox` 都是 200：
**安装形态下的 resource 解析也验证过**，不是只在 `target/debug` 里成立。AppImage
`--appimage-extract` 后有同样的 `usr/lib/HighOrder/webapp/`。
- Launcher 前端最终会在 `apps/desktop/`（React + Vite，和 `apps/webapp` 同栈），是 Tauri 的
  `frontendDist`，**不经** highorder 服务器，因此"无参"时不需要先起服务。M1 先用
  `crates/highorder_desktop/ui/` 里的两个静态页（`index.html`、`console.html`），
  没有打包器、没有 npm 依赖；需要文件选择器（M2）时再升级成真正的应用目录。

```
crates/highorder_cli/          # Cli / decide()，两个二进制共用
crates/highorder_desktop/
  src/main.rs                  # argv → launch::plan → 窗口 / 事件管线 / 子进程 / commands
  src/lib.rs                   # 把下面五个模块暴露成库，测试走 `--lib`
  src/launch.rs                # argv/输入 → Plan（Launcher/Serve/Run/Build/Migrate/Failure）
  src/launcher.rs              # 选择 → Choice → 与 CLI 相同的 argv（纯逻辑）
  src/recents.rs               # 最近打开（desktop.sqlite，rusqlite）
  src/session.rs               # 会话状态机（纯逻辑，无 Tauri，可单测）
  src/console.rs               # Sink trait + EventConsole
  src/assets.rs                # web 客户端来源优先级（env > resource > workspace）
  ui/launcher.html             # 无参时的选择器 + 会话面板
  ui/console.html              # Run/Task/Error 共用的控制台页
  icons/                       # icon.png / 32 / 128 / icon.ico
  capabilities/launcher.json   # core:default + dialog:allow-open（只给 launcher）
  capabilities/session.json    # 只给本地页面 core:default
  tauri.conf.json              # 窗口、withGlobalTauri、bundle.resources、dialog 插件
scripts/desktop-build.sh       # pnpm build:webapp → cargo tauri build
scripts/desktop-smoke.sh       # 真窗口/真端口/真关窗的冒烟
scripts/desktop-x11.py         # 无 xdotool 时按标题找窗、发 WM_DELETE_WINDOW
```

`Cargo.toml` 的 `members = ["crates/*"]` 会自动包含桌面 crate；但根 `Cargo.toml` 的
`default-members` 把它排除在外 —— 否则 `cargo build` / `cargo test` 会要求 GTK/WebKit
开发包。桌面用 `cargo build -p highorder_desktop` 显式构建；`highorder_cli` 在
default-members 里（无平台依赖）。CI 单独加一个 job（`libwebkit2gtk-4.1-dev`、
`libgtk-3-dev`、`libayatana-appindicator3-dev`），不塞进现有 rust shard 矩阵，
桌面依赖不拖慢语言层的验证。

M4 的现状：`crates/highorder_desktop` 是 `main.rs`（窗口、事件管线、子进程）+ 六个可测模块
（`launch`/`launcher`/`recents`/`session`/`console`/`assets`）+ 两个静态页 +
`tauri.conf.json`（`bundle.active: true`、resources、icon 列表、`withGlobalTauri: true`）。
依赖里有 `tauri-plugin-dialog`（Linux 默认 gtk3 后端，不需要 portal）和 `rusqlite`
（与 core 同一个 bundled 版本）。二进制名是 `highorder-desktop`。

## 7. 安全边界

| 项 | 决定 |
|---|---|
| 监听 | 默认 `127.0.0.1`；`--host` 显式才放开，UI 提示 |
| Serve 窗口的 origin | 允许 `http://127.0.0.1:*` 导航；那个页面是**远程 origin**，Tauri 默认不给它 IPC（没有 `dangerousRemoteDomainIpcAccess`），所以它只能"看应用" |
| capabilities | `session-*` 只开 `core:default`（事件监听）；`launcher` 开 `core:default` + `dialog:allow-open`（只有"选择文件/目录"这一个能力）；`shell` / 全盘 `fs` 不开，文件内容由应用自己读 |
| sidecar（若启用） | 只允许随包附带的绝对路径二进制，不做 `PATH` 查找 |
| CSP | 只作用于 Launcher（Tauri 自带前端）；Serve 窗口的 CSP 归 highorder 的 assets 管 |
| 日志 | `--log` 语义不变，但落 `<app_data>/logs/desktop.log`（窗口里没有 TTY 可看） |

## 8. 里程碑

| 阶段 | 内容 | 出口条件 |
|---|---|---|
| M0（spike，1–2 天）✅ | core 加 `serve_with` / `ServeHandle` / `describe`；最小 Tauri 窗口 bind 0 并加载包内 webapp | 端口回传正确；关窗即停；`cargo test -p highorder_core` 绿 |
| M1 ✅ | 抽 `highorder_cli`；桌面按 argv 直通（`run` → 窗口输出，`--serve` → 窗口加载端口） | 同一组参数在 CLI 与桌面行为一致（对照表 §1 全绿） |
| M2 ✅ | Launcher：选文件/选目录 + 拖拽 + `InputSummary` 清单 + 会话面板（子进程模型，§3.5）；`desktop.sqlite` 存最近打开 | 无参启动 → 选一个目录 → 点某个 `Program` → 跑起来 |
| M3 ✅ | `--watch`（Run 重跑 / Serve 重启并重新加载）、Stop/Rerun、Serve 会话默认落盘 | 改文件后 Run 窗口重跑、Serve 窗口重新加载 |
| M4 ✅ | resources 打包、图标、`desktop-build.sh`、`desktop-smoke.sh`、CI desktop job | deb/rpm/AppImage 均产出；解包后的 deb 二进制实测 resource 路径正确；CI 跑 unit + smoke；签名/公证留给发布流程 |

## 9. 测试

- **core**：`serve_with` 用 `bind("127.0.0.1:0")` 的单测（断言 `addr.port() != 0`、oneshot
  关停后任务结束）；`describe` 对 `examples/*.hola` 的快照，顺序稳定（Program 按声明序，
  Page 按 route）。
- **desktop 纯逻辑**（M4 后 41 个测试）：`launch.rs` 把 argv+输入映射成窗口（应用输入 →
  Serve、Program 与 Page 并存 → Run、编译错误 → Failure 并带 CLI 文案与退出码）；
  `launcher.rs` 的 `Choice::argv`（run / `--program` / `--serve`，`OsString` 不重编码路径）；
  `recents.rs`（顺序、去重、limit、`last_directory`、建目录、清空）；
  `assets.rs`（env > resource > workspace 的优先级、没有 `index.html` 的目录被跳过）；
  `session.rs` 的状态机（Starting/Running/Exited/Failed、Stop 幂等、首个结局不被覆盖）；
  `console.rs` 的 `EventConsole`（逐字写入、先声明要输入再阻塞、sender 被 drop 读作 EOF）。
  全部 `cargo test -p highorder_desktop --lib`；`#[tauri::command]` 只做转发。
- **end-to-end**：现有 Playwright 只覆盖 serve；桌面先给
  `scripts/desktop-smoke.sh`（`xvfb-run` 起 app、`describe` 一个 fixture、断言窗口出现）
  + 手工 checklist。真正的 UI 自动化留到 M4 之后再评估（Tauri 的 driver 是额外的构建链）。

### 9.1 M0 的手工验收

M0 只有一条链路，验收也就三条命令：

```sh
pnpm build:webapp                                   # 窗口里要看到真东西
cargo build -p highorder_desktop
xvfb-run -a ./target/debug/highorder-desktop <input.hola>
```

- 日志先出现 `highorder listening on http://127.0.0.1:<port>`，再出现 `session started`；
  端口是系统分配的（不是 8080），所以同时开两个会话不会撞。
- 窗口里是 `apps/webapp/dist` 渲染的页面：证明"进程内服务器 + webview 加载它"成立。
- 关窗口后，进程退出**之前**日志里应当有 `highorder stopped` 和 `stopped <url>`；
  之后该端口没有 LISTEN（`ss -ltn`）。这条是 M0 的核心断言，也是 `run_return` 那条坑的
  回归点。
- 已知不覆盖：Page 路由（`/inbox`）返回的是客户端 JSON 而不是 HTML —— 那是 webapp 现在
  只有一个 demo 外壳的事实，不是桌面的问题。
- 坏输入（编译错误、用法错误、端口被占）在 M1 之后开的是 `error` 窗口，不再是终端里一行
  stderr 之后什么都没发生。

### 9.2 M1 的手工验收

`pnpm build:webapp && cargo build -p highorder_desktop`，然后逐条跑（Xvfb 下同样成立）：

| 命令 | 期望 |
|---|---|
| `highorder-desktop examples/hello.hola` | 窗口显示 `Hello, Hola`，状态 DONE，标题 `… — done`，输入行**不出现** |
| 有 `ConsoleInput` 的程序 | 先出提示，输入框出现并聚焦；回车后程序继续 |
| `highorder-desktop examples/multi.hola --program bye` | 只有 `bye` |
| `highorder-desktop <含 Page 的文件>` | 不带 `--serve` 也开 Serve 窗口（应用输入），webview 加载该端口 |
| `highorder-desktop build app.hola` | 任务窗口显示 `built …`，`.hob` 写出来 |
| `highorder-desktop migrate app.hola --store data.json` | 任务窗口显示迁移报告 |
| 坏输入 / 用法错误 | 打开 `error` 窗口（不是静默退出），退出码显示在状态条 |
| `highorder-desktop` | Launcher 占位页 |
| 关窗口 | Serve：日志 `highorder stopped`；Run/Task：进程退出 |

M1 的验证用的是 X11 的 `WM_DELETE_WINDOW`（等同标题栏的 ×）与 XTest 输入，不需要
`xdotool`；步骤留在本节的表里，等 M4 的自动化再收编。

### 9.4 M3 的手工验收

| 操作 | 期望 |
|---|---|
| `highorder-desktop hello.hola --watch` | 首次运行后状态 `WATCHING`，「重新运行」「停止」可用 |
| 改 `hello.hola` | 同一窗口出现 `── re-running ──` 和新的输出，状态回到 `WATCHING` |
| 运行的 Program 阻塞在输入，点「停止」 | 状态 `EXIT 130`、输出里有 `cancelled`，输入行消失，可「重新运行」 |
| 停止后点「重新运行」 | 新一次运行开始（`── re-running ──`），watch 恢复 |
| 普通（不带 `--watch`）运行结束 | 状态 `DONE`，「重新运行」可用，再点一次能重跑 |
| `highorder-desktop shop --serve --watch` | 首次启动出端口；改 `.hola` 后日志 `change detected; restarting` + 新端口，窗口重新加载到新 URL |
| 关带 watch 的 Serve 窗口 | 日志 `highorder stopped` + `session stopped`，进程退出，端口无监听 |
| Serve 会话的数据目录 | `<app_data>/sessions/<pid>/` 下出现 `store.sqlite` / `sessions.sqlite`；Run 会话不产生文件 |

已实测：watch 重跑与分隔行、Stop→`EXIT 130`+`cancelled`、Stop 后 Rerun、Serve watch
重启到新端口并重新加载、关窗优雅停服、默认数据目录。上面每一条都用 X11 的
`WM_DELETE_WINDOW`/XTest 驱动，没有 `xdotool`。

### 9.5 自动化：`scripts/desktop-smoke.sh`

前几节的手工表是"人看截图"，M4 之后 CI 能自己跑的是生命周期本身：

| 用例 | 断言 |
|---|---|
| `run` | 窗口出现（标题含 `hello.hola`）→ 发 `WM_DELETE_WINDOW` → 进程在 15s 内退出、日志无 `Error:` |
| `serve` | 日志里有 `http://127.0.0.1:<port>` → `GET /inbox` 是 200（真实路由，不是存活探测）→ `/_ho/api/health` 200 → 关窗后再 `curl` **连不上**（监听真的没了） |
| `launcher` | 无参启动出现标题 `选择要运行的程序` → 关窗退出 |

实现上没有 `xdotool` 依赖：`scripts/desktop-x11.py` 用 Xlib 枚举窗口、按标题子串匹配、
发 `WM_DELETE_WINDOW`（就是标题栏的 ×）。没有 `DISPLAY` 时脚本自己
`exec xvfb-run -a "$0"`，所以本地和 CI 是同一条命令：

```sh
cargo build -p highorder_desktop && scripts/desktop-smoke.sh
```

CI 的 `desktop` job（`.github/workflows/ci.yml`）先装 GTK/WebKit 开发包、构建
`apps/webapp/dist`（resources 校验要求它存在），再跑 `cargo build`、
`cargo test -p highorder_desktop --lib`、`cargo test -p highorder_cli` 和这条冒烟。

### 9.3 M2 的手工验收

同样的环境，逐条跑：

| 操作 | 期望 |
|---|---|
| `highorder-desktop` | Launcher 窗口：路径输入、两个选择按钮、空的会话/最近列表 |
| 「选择文件…」 | 原生 GTK 选择器，带 `Hola` 过滤，从上次的目录开始；选中后出清单 |
| 「选择目录…」 | 同上，`DIRECTORY` + 目录里的 Pages/Programs |
| 路径输入 + 回车 | 与选择器同样出清单；失败的输入在红框里显示 CLI 文案 |
| 拖入 `.hola` / 目录 | 与选择器同样出清单（Rust 侧 `DragDrop` → `launcher://selection`） |
| 点某个 Program 的「运行」 | 新窗口；`ps` 里能看到 `highorder_desktop <input> --program <name>` |
| 点「作为应用打开」 | 新窗口加载该端口；`ps` 里是 `highorder_desktop <input> --serve` |
| 关掉子窗口 | Launcher 的会话行变成 `exit 0`（1 秒轮询） |
| 「停止」 | 子进程被杀，会话行变成 `stopped` |
| 关掉 Launcher | 日志 `N session window(s) are still open`；子窗口继续活着 |
| 最近打开 | 选择/拖拽后立即出现，重复打开只更新时间；「清空」后为空 |

已实测：Launcher、GTK 选择器（Hola 过滤 + 上次目录）、路径输入、`describe` 清单、
`运行`/`作为应用打开` 两个子进程、会话状态与「停止」、关 Launcher 后子窗口存活。
拖拽在 Xvfb 下没有模拟（需要 Xdnd 协议），代码路径与选择器共用 `describe` + 同一个
渲染函数；它的自动化留到 M4。

## 10. 待定（实现前要拍板）

已拍板、不再讨论的：**每个会话一窗口**（§4）、**`--watch` 沿用轮询**（§4）、
**会话与 Store 走 SQLite、按扩展名选后端**（§3.4）、**Serve 默认落盘 / Run 默认不落盘**
（§3.4）。

1. **会话表增长**：`SessionBackend::load/save` 是全表语义，SQLite 侧已经是整表事务；
   将来会话数很大时再加 `save_one` / `load_one` 的增量接口（trait 扩展，不是新后端）。
2. **跨监听与手动重跑的竞态**：现在"watch 醒来"和"点 Rerun"共用一条信号通道，不会并发
   启动两次；如果以后要"运行中直接重启"，需要把 Rerun 改成 cancel+restart，并把这次运行
   标记为 superseded 而不是 cancelled。
3. **不做的事**：Launcher 不内置编辑器（编辑器是 `docs/hola/editor-support.md` 的事），
   也不做"从桌面安装/升级应用包"。
