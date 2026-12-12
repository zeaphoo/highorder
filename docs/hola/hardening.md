# 加固工具：fuzz、Miri、bench、CI 分片

本文说明 P8 的四类工具各自防什么、在本仓库怎么跑，以及哪些不属于门禁。

> 相关：[roadmap.md](./roadmap.md) P8、[vm-testing.md](./vm-testing.md)、
> [editor-support.md](./editor-support.md)、[artifact.md](./artifact.md)、
> [serve.md](./serve.md) §3.2（HTTP 加固）、[data-model.md](./data-model.md)（Store）。

## 1. Fuzz

**防什么**：任意字节把 tokenizer/parser/compiler/regex/VM 弄崩、挂死或 panic。
它不验证业务规则；属性测试负责规则，fuzz 负责“意料之外的输入”。

目录：

```text
fuzz/
  Cargo.toml                 # 独立 workspace，不参与 cargo test --workspace
  fuzz_targets/tokenize.rs   Tokenizer
  fuzz_targets/parse.rs      Parser
  fuzz_targets/compile.rs    Parser → compile_root
  fuzz_targets/regex.rs      validate + is_match（NUL 分隔 pattern/input）
  fuzz_targets/vm.rs         compile_root → VM，10k 指令预算
  corpus/                    seed
```

```bash
cargo install cargo-fuzz
scripts/fuzz-smoke.sh                 # 每个 target 15 秒
FUZZ_SECONDS=60 scripts/fuzz-smoke.sh # 本地长跑
```

- 崩溃写入 `fuzz/artifacts/<target>/`，该目录不入库；
- VM target 必须带预算，否则一个死循环会让 fuzz 永不返回；
- CI 只跑短 smoke；长时间 fuzz 放本地或 nightly。

## 2. Miri

**防什么**：`unsafe` 的 UB——越界、use-after-free、别名违规、未初始化读取、
非法值、数据竞争，以及 `Waker`/`Pin`/裸指针的假设。

`scripts/miri.sh` 覆盖：

| 目标 | 内容 |
|---|---|
| `hola_core` | Hash/Protocol，纯代码 |
| `hola_bytecode` | `Shared`/`AnyObj`/`AssertSync`/`Dismantle` |
| `hola_compiler` | 编译期 lowering，新增的语义检查 |
| `hola_system` | Console handler（`MemoryConsole`，不碰真实终端） |
| `hola_wasm` | `hola_alloc`/`hola_parse`/`hola_free` 的 ABI；跳过读语料文件的两个测试 |
| `hola_vm` | lib、`vm_p1..p5`、values、instructions、properties |

不跑：

- `hola_http`（hyper/tokio/网络）
- `highorder_core`（tokio、文件系统、server）
- 50k 层嵌套与 300 层递归（栈深度测试，不是 UB 测试）

```bash
scripts/miri.sh
```

## 2.1 HTTP 与 Store 的加固

这些不是 fuzz/Miri 能覆盖的，放在路由器与后端的测试里：

| 防线 | 测试 |
|---|---|
| body 上限 | `header_and_body_limits_are_enforced` |
| header 数量/字节 | 同上 |
| 同源/CORS/preflight | `a_foreign_origin_is_refused…`、`an_allowed_origin…` |
| 路径穿越 | `traversal_is_refused_before_static_serving` |
| 错误脱敏 | `a_public_report_hides_host_text_and_directories` |
| 身份与登录重签 | `identity_headers_reach_the_user_global`、`login_rotates_the_cookie…` |
| Store 单进程 | `StoreLock` 测试 + `server::tests::a_second_server_cannot_use_the_same_store` |
| Store 故障 | 读/写失败返回 500 `store_unavailable`，不把损坏快照当空库 |
| 登出吊销 | `Logout` 后同一身份头保持匿名，直到 `X-HighOrder-Login: 1` |
| SQLite 备份/恢复 | `backup_and_restore_keep_the_snapshot` |
| 100k 行基线 | `one_hundred_thousand_rows_load_and_save_in_reasonable_time` |

SQLite 使用 WAL + `synchronous=FULL`，每次保存是一个事务；崩溃后由 SQLite 回放日志。
JSON 后端用 temp + rename，崩溃只会留下旧的完整快照或临时文件。

## 3. Bench 基线

**防什么**：性能悄悄退化。不是“跑得更快”，而是“知道什么时候变慢”。

当前 bench：

| crate | 内容 |
|---|---|
| `hola_parser` | 100 / 5000 条命令的解析 |
| `hola_compiler` | 100 / 1000 条命令的 lowering（AST 只建一次） |
| `hola_vm` | 算术、对象、索引、调用、迭代、字符串 |

```bash
scripts/bench.sh check           # 只编译 bench，CI 用
scripts/bench.sh save local      # 保存本机基线 target/criterion
scripts/bench.sh compare local   # 与基线比较
```

- Criterion 基线是本机/本 checkout 的 `target/criterion`，不是可提交的绝对数字；
- CI runner 噪声大，普通 PR 只做 `check`（保证能编译）；
- nightly/本地做 `save`/`compare`，超过约 15% 再判断是否回归；
- 新增 bench 必须使用固定输入，不依赖时钟/网络/随机。

## 4. CI 分片

**防什么**：一个大 `cargo test --workspace` 串行拖慢全部，且一个 crate 失败后
其他 crate 的结果要等很久。

`.github/workflows/ci.yml` 现在是：

| job | 内容 |
|---|---|
| `verify` | fmt、spec coverage、wasm release 构建 |
| `rust (frontend)` | `hola_core` / `hola_parser` / `hola_bytecode` / `hola_compiler` / `hola_wasm` |
| `rust (runtime)` | `hola_vm` / `hola_system` / `hola_http` |
| `rust (platform)` | `highorder_core` / `highorder` |
| `editor` | wasm + CodeMirror |
| `webclient` | core/react/element/theme + webapp build |
| `e2e` | Playwright + 真二进制 |
| `miri` | `scripts/miri.sh` |
| `fuzz` | `scripts/fuzz-smoke.sh`（短跑） |
| `bench` | `scripts/bench.sh check` |

分片按 crate 依赖边界，不按测试文件随机切：每个 job 都能独立解释失败。

## 5. P8 一致性补强

### Store 事务锁

`AppState::lock_store` 覆盖“读快照 → 执行 → 写回”。HTTP 的 `/run`、信封调用、
Service、Page GET/event 和每个 WebSocket call 都持有它；WS 在 fan-out 前释放。
没有它，两个并发读-改-写会从同一快照出发并丢掉一次更新。Session 不拿这把锁，
维持 last-write-wins，但会话表本身有互斥，不同会话不会互相覆盖。

测试：`router.rs` 的探针后端同时记录并发重叠，两个并发 +1 都保留且最大重叠为 1；
`state.rs` 用 64 路并发检查会话 id 唯一、不同会话写入不丢。

**进程边界**：`StoreLock` 在 `--store` 旁创建 `PATH.lock` 并做非阻塞排它锁
（Unix `flock`，Windows `LockFileEx`）。
服务端在编译和 bind 之前拿锁，控制台在读写快照前拿锁，`migrate` 同样在启动时拿锁；
第二个进程直接报 “another highorder process is already using this store”，不会两个
进程同时服务一个 app。锁放在 sidecar 上，因为快照保存是 temp + rename，会替换 inode。
测试：同一路径第二次 `StoreLock::acquire` 失败、drop 后可重新获取、不同 store 互不阻塞；
`server.rs` 验证被锁住时 `serve` 在 2 秒内返回错误。

### `.hob` v2：序列化 `Unit`

`highorder build` 现在写 v2：`compiled` 里是 `CompiledFile` 及每个程序的
`Unit`（指令、函数/入口表、静态表、常量、全局、debug info）。加载 v2 走
`load_compiled`，不读源码重编译；v1 仍按源码输入包编译。派生索引不落盘，
反序列化后用 `Unit::rebuild_indexes()` 重建。JSON 的哈希键 map 以排序后的
字符串键写出，保持可复现。

测试：`artifact.rs` 证明构建后改源码不影响产物、v1 仍可读、v2 Page/Service
在源码删除后仍能装配；`unit.rs` 证明 `Unit` JSON round-trip 与索引重建。
