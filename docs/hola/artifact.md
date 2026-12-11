# 构建产物：`.hob` v1

本文定义 `highorder build` 写出的单文件构建产物，以及 `highorder` 如何读取它。
它不是字节码缓存规范；v1 是**经过校验的输入包**，加载时重新编译。字节码
（`Unit`）序列化留给后续格式版本。

> 状态：**v1 已实现**。权威实现在
> `crates/highorder_core/src/artifact.rs`，本文与实现、测试必须同改。

相关：[modules.md](./modules.md) §7（命令行与输入集合）、
[vm-migration.md](./vm-migration.md) R3（未来序列化 `Unit`）。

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
  "version": 1,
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
  ]
}
```

| 字段 | 类型 | 必需 | 含义 |
|---|---|---|---|
| `format` | string | 是 | 固定为 `highorder-artifact`。不匹配即不是本格式 |
| `version` | integer | 是 | 格式版本。v1 为 `1`；读取器只接受完全相等 |
| `base` | string | 是 | `Serve.website` / `Serve.static` 相对路径的基准目录；见 §4 |
| `programs` | string[] | 是 | 构建时用户声明的 `Program` 入口名；无名为 `"main"`。不含编译器合成的 Page/Service/事件/迁移程序 |
| `pages` | string[] | 是 | `Page.name`，按构建时顺序 |
| `services` | string[] | 是 | `"{METHOD} {PATH}"`，按构建时顺序 |
| `migrations` | string[] | 是 | `Migration.name`，按构建时顺序 |
| `sources` | object[] | 是 | 编译输入，至少一项；见 §3 |

`programs` / `pages` / `services` / `migrations` 是**构建期摘要**，用于检查和
诊断展示；执行不依赖它们。改写它们不会改变运行语义。读取器不校验摘要与
`source` 是否一致——真正的权威是 `sources` 重新编译的结果。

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
- 源码里的相对 `Serve` 路径不以 `name` 为基准，而用 `base`。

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

## 5. 构建（写）

`highorder build INPUT [-o OUTPUT]`：

1. 用与运行相同的规则加载输入（文件或目录；目录递归、跳过点文件/符号链接）。
2. 用标准函数集完整编译一次。**编译失败则不写产物**，错误带原始文件名与位置。
3. 写 `format` / `version` / `base` / 摘要 / `sources`。
4. 原子替换输出：先写同目录临时文件，再 `rename` 到目标；失败时删除临时文件。

构建成功只表示输入在当时能通过编译；产物不是缓存，源码之后怎么改都不会
改变产物内容。

## 6. 加载（读）

`highorder app.hob`、`highorder app.hob --serve`、`highorder migrate app.hob ...`
都把 `.hob` 当输入：

1. 按扩展名识别为产物。
2. 解析 JSON，检查 `format`、`version`、非空 `sources`。
3. 用 `sources` 作为编译输入重新编译；不访问 `name` 指向的文件。
4. 之后走与源码完全相同的入口规则：`--program` / 应用默认 / `--serve`。

因此：

- 控制台、Page/Service、迁移的 round-trip 与源码执行一致；
- 运行期错误的位置来自 `sources.name` 与源码行列；
- 产物里的源码仍然经过完整编译期检查，不能靠改 JSON 绕过语言规则。

## 7. 版本与兼容

- 读取器只接受 `version == 1`；更低或更高都报错，不做猜测性兼容。
- `format` 不匹配报错。
- `version` 变化意味着字段布局可变。当前 v1 的字段不会在 v1 内增删；新增
  可选字段也必须先升 `version`。
- 未来版本可以把 `sources` 换成序列化的 `Unit`；读取器按 `version` 分派，
  不需要靠扩展名或内容猜测。

## 8. 非目标

- **不是签名/加密格式**：产物是可信输入，和源码一样经过编译器检查，但不提供
  来源认证。
- **不是缓存**：没有构建时间、编译器版本或依赖哈希；不要用它判断“是否过期”。
- **不是部署清单**：`--assets`、端口、Store 路径等部署参数不进产物。
- **不是稳定 ABI**：v1 的 JSON 只保证同一 `version` 内可读，不承诺跨大版本。

## 9. 对照测试

| 行为 | 用例 |
|---|---|
| 文件构建后执行结果一致 | `artifact.rs` `a_built_artifact_round_trips_through_the_console` |
| `base` 写入与 `version` 拒绝 | `artifact.rs` `the_artifact_records_its_base_and_rejects_a_future_version` |
| 非产物 JSON 拒绝 | `artifact.rs` `an_ordinary_json_file_is_not_an_artifact` |
| 编译失败不写文件 | `artifact.rs` `build_does_not_write_on_a_compile_error` |
| `source` 变化触发监听 | `source.rs` `a_fingerprint_changes_when_a_source_changes` |
