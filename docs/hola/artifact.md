# 构建产物：`.hob` v2

本文定义 `highorder build` 写出的单文件构建产物，以及 `highorder` 如何读取它。
v2 是**带版本号的编译产物**：`sources` 仍然保留用于检查与诊断，但运行时执行的是
`compiled` 里序列化的 `Unit`，不会在加载时重新编译。v1（纯输入包）仍可读取。

> 状态：**v2 已实现**。权威实现在
> `crates/highorder_core/src/artifact.rs`；`Unit` 的 serde 表示在
> `crates/hola_bytecode`。本文与实现、测试必须同改。

相关：[modules.md](./modules.md) §7（命令行与输入集合）、
[vm-migration.md](./vm-migration.md) R3（`Unit` 序列化）。

## 1. 文件识别

- 扩展名是 `.hob`。CLI 只按扩展名识别，不嗅探内容；`.hob` 文件必须是本文
  定义的 JSON，否则报 “not a HighOrder artifact”。
- 默认输出路径是输入路径换扩展名：`app.hola` → `app.hob`，
  `shop/` → `shop.hob`。`-o/--output` 可以覆盖。
- 文件是 UTF-8 JSON，按 `serde_json` 的 pretty 格式写出，字段顺序固定为下文
  的顺序。JSON 的空白与字段顺序不属于语义，读取器按字段名解析。

## 2. 顶层结构

```json
{
  "format": "highorder-artifact",
  "version": 2,
  "base": "/work/shop",
  "programs": ["hello"],
  "pages": ["home"],
  "services": ["GET /api/todos"],
  "migrations": ["rename_title"],
  "sources": [
    {
      "name": "/work/shop/app.hola",
      "source": "Program { ... }\n"
    }
  ],
  "compiled": {
    "programs": [
      {
        "name": "main",
        "unit": { "logic": { "storage": { "instructions": [] }, "functions": {} }, "debug": null },
        "data": []
      }
    ],
    "pages": [],
    "modals": [],
    "services": [],
    "serve": null,
    "migrations": [],
    "warnings": []
  }
}
```

| 字段 | 类型 | 必需 | 含义 |
|---|---|---|---|
| `format` | string | 是 | 固定为 `highorder-artifact`。不匹配即不是本格式 |
| `version` | integer | 是 | 格式版本。当前写入 `2`；读取 `1` 或 `2` |
| `base` | string | 是 | `Serve.website` / `Serve.static` 相对路径的基准目录；见 §4 |
| `programs` | string[] | 是 | 构建时用户声明的 `Program` 入口名；无名为 `"main"`。不含编译器合成的 Page/Service/事件/迁移程序 |
| `pages` | string[] | 是 | `Page.name`，按构建时顺序 |
| `services` | string[] | 是 | `"{METHOD} {PATH}"`，按构建时顺序 |
| `migrations` | string[] | 是 | `Migration.name`，按构建时顺序 |
| `sources` | object[] | 是 | 编译输入，至少一项；见 §3 |
| `compiled` | object | v2 必需 | 序列化的 `CompiledFile`；见 §5 |

`programs` / `pages` / `services` / `migrations` 是**构建期摘要**，用于检查和
诊断展示；v2 执行不依赖它们。改写它们不会改变运行语义，真正的权威是 `compiled`。

## 3. `sources`

每个元素：

| 字段 | 类型 | 必需 | 含义 |
|---|---|---|---|
| `name` | string | 是 | 源码在构建时的名字，直接用于 `file:line:column` 报错 |
| `source` | string | 是 | 完整源码文本，UTF-8 |

规则：

- `sources` 顺序就是构建时 `load_input()` 的顺序：文件输入是单个文件；
  目录输入是递归收集 `.hola` 后按路径排序。文件顺序无语义，但产物必须可复现。
- `name` 原样保存，不要求是绝对路径，也不要求文件仍存在。它是诊断标签，
  不是读取指令；加载产物不会去读 `name` 指向的磁盘文件。
- `sources` 为空是错误（`artifact has no sources`）。
- 同一 `name` 出现多次不特殊处理；编译器的重名规则仍然适用。
- v2 运行时不读取 `sources`；它用于检查、diff 和 v1 兼容。源码里的相对 `Serve`
  路径不以 `name` 为基准，而用 `base`。

## 4. `base`

`base` 是构建输入对应的目录：

| 构建输入 | `base` |
|---|---|
| 目录 `shop/` | `shop` 本身 |
| 文件 `shop/app.hola` | `shop/`（文件父目录） |
| 没有父目录的文件 `app.hola` | `.` |

`Serve.website.from` / `Serve.static.from` 的解析与源码构建一致，都是
`base.join(from)`；`path:` 形式不拼接 `base`。因此把 `.hob` 移到别处时，
相对静态目录仍按构建时的 `base` 找，而不是按产物所在目录找。绝对路径不受影响。

## 5. `compiled`（v2）

`compiled` 是 `hola_compiler::CompiledFile` 的 JSON 表示：

| 字段 | 含义 |
|---|---|
| `programs` | 每个 `CompiledProgram { name, unit, data }`；Page/Service/Modal/事件/迁移的合成程序也在内 |
| `pages` | `PageDecl`（name/route/program/events/valid/refresh/inputs） |
| `modals` | `ModalDecl`（name/program） |
| `services` | `ServiceDecl`（method/path/auth/program） |
| `serve` | `ServeDecl`（website/static/websocket）或 `null` |
| `migrations` | `MigrationDecl`（name/pause_ms/program/table） |
| `warnings` | 编译期警告文本 |

`unit` 包含执行所需的一切：

- `logic.storage.instructions`：指令流；
- `functions` / `entries`：函数与入口表；
- `static_strings` / `static_object_keys` / `drop_sets`：静态表；
- `constants` / `globals` / `globals_rev`：常量与全局槽；
- `debug`：源文件表、行首偏移、span、对象树位置与函数名。

`static_string_index` / `static_object_keys_index` 是派生索引，不写入产物；
加载后由 `Unit::rebuild_indexes()` 重建。哈希键的 map 以字符串数字键加排序写出，
保证同一输入的产物可复现，也避免 JSON 对象键必须是字符串的限制。

## 6. 构建（写）

`highorder build INPUT [-o OUTPUT]`：

1. 用与运行相同的规则加载输入（文件或目录；目录递归、跳过点文件/符号链接）。
2. 用标准函数集完整编译一次。**编译失败则不写产物**，错误带原始文件名与位置。
3. 写 `format` / `version: 2` / `base` / 摘要 / `sources` / `compiled`。
4. 原子替换输出：先写同目录临时文件，再 `rename` 到目标；失败时删除临时文件。

构建成功只表示输入在当时能通过编译；产物不是缓存，源码之后怎么改都不会
改变产物内容（v2 尤其如此，运行时不再读源码）。

## 7. 加载（读）

`highorder app.hob`、`highorder app.hob --serve`、`highorder migrate app.hob ...`
都把 `.hob` 当输入：

1. 按扩展名识别为产物。
2. 解析 JSON，检查 `format`、`version`、非空 `sources`；v2 还要求 `compiled`。
3. **v2**：直接使用 `compiled`，对每个 `program.unit` 调用 `rebuild_indexes()`；
   **v1**：用 `sources` 重新编译。
4. 之后走与源码完全相同的入口规则：`--program` / 应用默认 / `--serve`。

因此：

- 控制台、Page/Service、迁移的 round-trip 与源码执行一致；
- 运行期错误的位置来自序列化的 debug info（v2）或 `sources.name` + 源码行列（v1）；
- v2 不重新编译，所以不能靠改 `sources` 改变行为；改 `compiled` 是改字节码，
  读取器只做结构反序列化，不保证拒绝任意手改的单元。

## 8. 版本与兼容

- 当前写入 `version == 2`；读取器接受 `1` 和 `2`，其他版本报错，不做猜测性兼容。
- `format` 不匹配报错。
- v1 没有 `compiled`，按输入包重新编译；v2 有 `compiled`，不重新编译。
- `version` 变化意味着字段布局可变。当前 v2 的字段不会在 v2 内增删；新增
  可选字段也必须先升 `version`。
- 未来版本可以替换 `compiled` 的编码（例如更紧凑的二进制），读取器按
  `version` 分派，不需要靠扩展名或内容猜测。

## 9. 非目标

- **不是签名/加密格式**：产物是可信输入，和源码一样经过编译器检查，但不提供
  来源认证。
- **不是缓存**：没有构建时间、编译器版本或依赖哈希；不要用它判断“是否过期”。
- **不是部署清单**：`--assets`、端口、Store 路径等部署参数不进产物。
- **不是稳定 ABI**：v2 的 JSON 只保证同一 `version` 内可读，不承诺跨大版本。

## 10. 对照测试

| 行为 | 用例 |
|---|---|
| 文件构建后执行结果一致 | `artifact.rs` `a_built_artifact_round_trips_through_the_console` |
| 构建后改源码不影响产物 | `artifact.rs` `an_artifact_runs_its_units_after_the_source_changes` |
| v1 仍按源码编译 | `artifact.rs` `a_version_1_artifact_still_compiles_its_sources` |
| `base` 写入与 `version` 拒绝 | `artifact.rs` `the_artifact_records_its_base_and_rejects_a_future_version` |
| 非产物 JSON 拒绝 | `artifact.rs` `an_ordinary_json_file_is_not_an_artifact` |
| 编译失败不写文件 | `artifact.rs` `build_does_not_write_on_a_compile_error` |
| `Unit` JSON round-trip 与索引重建 | `hola_bytecode` `a_unit_round_trips_through_json_and_rebuilds_indexes` |
| v2 无源码也能装配 Page/Service | `server.rs` `a_v2_artifact_assembles_pages_and_services_without_sources` |
| `source` 变化触发监听 | `source.rs` `a_fingerprint_changes_when_a_source_changes` |
