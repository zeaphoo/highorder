# 值层：字符串、集合、数字、日期与正则

本文定义**值上的常用操作**：调什么函数、边界怎么算、哪些不做。

> 状态：**已实现**：字符串、集合（含 `lookup`）、高阶函数、数字与显示、
> 日期/时间、正则。语料在 `crates/highorder_core/tests/values.rs`、
> `regexes.rs`、`semantics/` 与 `compile_errors/`。日期类型见
> [types.md](./types.md) §9.5；`divide` 的舍入模式见 §5。
>
> 相关：[types.md](./types.md)（值类型与相等）、[expressions.md](./expressions.md) §5（运算与调用）、
> [data-model.md](./data-model.md) §2（`Property` 上的约束）、
> [builtin-objects.md](./builtin-objects.md) §5.3（`Validate`）。

## 1. 原则：三层，逃生舱必须可控

| 层 | 谁来提供 | 例子 |
|---|---|---|
| **常用有名字** | 运行时函数 / 封闭枚举，带语料 | `trim`、`sort`、`format: "email"` |
| **少数字面量** | 语法层接受的字面量 | `sort(list, "-created")`、`format_date(d, "yyyy-MM-dd")` |
| **逃生舱** | 正则、具名 `Function` | `pattern: "…"`、`validate: "is_strong_password"` |

三条规则，后面每一节都按它检查：

1. 常用操作用**名字**表达，不要让用户去写正则、写模板；
2. 逃生舱必须**静态可控**：字面量、时间上界、长度上限（§7）；
3. 不隐式转换、不依赖环境（locale、时区、随机）——同一份数据在任何机器上算同一个结果。

## 2. 字符串

统一规则：

- `null` 入参得 `null`（[expressions.md](./expressions.md) §5.2）；
- 一律按**字符**（不是字节），与 `len`、`s[i]`、切片一致（[types.md](./types.md) §4）；
- 返回新字符串，不改原值。

| 函数 | 语义 | 边界 |
|---|---|---|
| `trim(s)` | 去掉首尾 Unicode White_Space | 全空白 → `""` |
| `upper(s)` / `lower(s)` | Unicode **简单**大小写映射 | `ß` 不展开成 `SS`（长度不变，可预测）；**不做** locale 相关映射（土耳其语 `i` 这类问题不进值层） |
| `split(s, sep)` | 按**字面**分隔符切 | `sep: ""` → 按字符切；末尾分隔符产生末尾空串（`"a,"` → `["a", ""]`）；`sep` 不出现 → `[s]`；`s: ""` → `[]` |
| `replace(s, from, to)` | **全部**替换，字面量匹配 | `from: ""` 是**错误**（不是"在每个字符之间插入"） |
| `starts_with(s, p)` / `ends_with(s, p)` | 字面量前缀 / 后缀 | 空 `p` 得 `true` |
| `index_of(s, p)` | 0 起字符下标，找不到得 **`null`** | 不用 `-1`：与 `s[i]` 越界得 `null` 一致，也避免"`-1` 是合法下标"的负数歧义 |
| `pad_start(s, n, fill)` / `pad_end(s, n, fill)` | 补到 `n` 个字符 | `n <= len(s)` 原样返回；`fill` 必须是**单个字符**，否则错误 |
| `matches(s, pattern)` | 正则**搜索**（§7） | 语法错 → 错误；无匹配 → `false` |

不提供：字符串模板（`Format` 是兼容对象）、`to_json`/`from_json`（`Fetch` 的 `as:` 负责）、
`printf` 风格的格式化（会引入第二套格式语法）。

## 3. 集合

- 首参 `null` → `null`（与字符串、`len` 一致）；
- 入参不是 `list` → **错误**（不静默返回空集合）；
- 返回新 `list`，不改原值；
- 元素比较一律按 [types.md](./types.md) §5.3 的深度相等。

| 函数 | 语义 |
|---|---|
| `lookup(list, key)` | 按 `_id` 找第一行；没有得 `null` |
| `lookup(list, field, value)` | 按字段找第一行；没有得 `null` |
| `sort(list)` | 按值排序；元素必须同类型且可比，否则错误 |
| `sort(list, "-created")` | 对象列表按字段；`-` 前缀倒序；字段缺失视为 `null`（排在最前，与 `order_by` 一致） |
| `unique(list)` | 保序去重，按深度相等 |
| `reverse(list)` | 反转 |
| `flatten(list)` | **只展开一层**；要展平多层就多调一次（避免"展几层"这种隐含参数） |
| `sum(list)` / `avg(list)` / `min(list)` / `max(list)` | 只接受数字；空集合：`sum` 得 `0`，其余得 `null` |
| `take(list, n)` / `skip(list, n)` | 负数从末尾算；越界**截断**（与切片规则一致） |
| `map(list, "fn")` | 每项调一次 `fn`，结果组成新列表（§4） |
| `filter(list, "fn")` | `fn` 返回真值的项保留 |
| `reduce(list, "fn", init)` | 累积器从 `init` 开始，逐个调用 |
| `any(list, "fn")` / `all(list, "fn")` | 短路；空集合：`any` 得 `false`，`all` 得 `true` |

两条硬规定：

- **`sort` 是稳定排序**（相等元素保持原顺序），否则分页会漂；
- **`sort` 的字段语法与 `Query.order_by` 完全一致**（`"-created"`），一处心智，两个地方能用。

`sum` 的类型按 `+` 的规则累积（[types.md](./types.md) §9.2）：`int` 列表得 `int`，
出现 `bigint` 得 `bigint`，出现 `decimal` 得 `decimal`；`float` 只能与 `float` 相加，
混入其他数值类型是错误。

## 4. 高阶函数只接受具名函数

`map` / `filter` / `reduce` / `any` / `all` 的第二个参数是**字符串**——一个
`Function` 的名字（[flow.md](./flow.md) §4.1），不是 lambda：

```hola
Function {
    name: "is_done"
    locals: { item: null }
    result: {{ locals.item.done == true }}
}

Program {
    locals: { todos: [ … ] }
    ConsoleOut { text: {{ str(len(filter(locals.todos, "is_done"))) }} }
}
```

| 函数 | 传给被调 `Function` 的 `locals` |
|---|---|
| `map` / `filter` / `any` / `all` | `{ item, index }` |
| `reduce` | `{ acc, item, index }` |

> 当前实现：`map` / `filter` / `reduce` / `any` / `all` 已在编译期降成迭代 + `Call`；
> 名字必须是字符串字面量。

三条后果，都是刻意的：

- **`Function` 是纯的**，所以 `map` 不会引入执行顺序问题，也不会出现"遍历中被改"；
- **名字是静态的**：`filter(list, {{ locals.fn_name }})` 不合法，与 `pattern` 不能拼接同理；
- **参数是命名的**：函数声明里没写的键被忽略，写了的没传就用默认值——与
  `InvokeFunction.args` 完全一致。

要 lambda 的需求一律走 `Function`：值必须可序列化（[data-model.md](./data-model.md) §8）。

## 5. 数字与显示

| 函数 | 语义 |
|---|---|
| `format_number(v, decimals)` | 返回字符串，固定小数位，舍入 **half-even**（与 [types.md](./types.md) §9.4 一致） |

**不提供**千分位、货币符号、百分比：那是显示层的 i18n（客户端 `locales/`），
不是值语义。值层只负责"算出正确的十进制串"。

`round_to`（计算，改值）与 `format_number`（显示，返回串）是两件事，别混。

## 6. 日期与时间

名字、存储形态与比较规则在 [types.md](./types.md) §9.5。这里只列函数：

| 函数 | 返回 | 说明 |
|---|---|---|
| `format_date(v, "yyyy-MM-dd")` | `string` | token 集只有 `yyyy` `MM` `dd` `HH` `mm` `ss`；**不做** `strftime` 的 `%` 语法 |
| `format_datetime(v, "yyyy-MM-dd HH:mm:ss")` | `string` | 同上；输入必须是 `datetime` |

日期算术用表达式运算符：`d + n` / `d - n`（天）、`d1 - d2`（天数）、
`dt + n` / `dt - n`（秒）、`dt1 - dt2`（秒数）。当前时间不进入值层：
`fn.now()` / `fn.today()` 需要宿主时钟，CLI 与 HTTP 都不注入它，所以没有这两个函数。

时区：`date` 不带时区，`datetime` 一律 UTC。**不提供本地时区**——那会把"同一份数据在不同
机器上算不同结果"引进来，与 §1 第 3 条冲突。

## 7. 正则：线性时间，禁止回溯

> 状态：已实现。引擎是 Rust `regex`；子集与缓存见 `hola_bytecode::regex`。

### 7.1 引擎约束（写进规范，不是留给实现）

| 约束 | 规定 | 理由 |
|---|---|---|
| **时间上界** | 匹配必须是输入长度的**线性函数**（`O(n·m)`，`m` 为程序大小） | 回溯引擎的最坏情形是指数级，一条 `(a+)+$` 配 30 个字符就能打满 CPU |
| **语法子集** | 只接受 §7.2 列出的构造；反向引用、环视、原子组、条件、递归一律**编译期错误** | 这是"线性时间"和"跨实现一致"的交集 |
| **匹配语义** | **leftmost-first**（不是 POSIX 的 leftmost-longest） | 与大多数作者的心智一致；差异见 §7.7，免得写惯了 `grep -E` 的人踩 |
| **参照实现** | 语义以 Rust `regex` 为准（规范里不承诺可切换到别的匹配语义） | 实现与规范要能互相验证：同一份用例两边同结果 |
| **锚定** | `Property.pattern` / `Validate` 的 `pattern` 是**整体匹配**（等价于 `\A…\z`）；表达式函数 `matches()` 是**搜索** | 否则 `pattern: "abc"` 会通过 `"1abc2"`，这是最常见的误用 |
| **输入上限** | 单次匹配的输入 ≤ 1 MiB，超出报错 | "线性"不等于"快"：1 KiB 的响应和 100 MB 的响应不是一个量级 |
| **pattern 上限** | 字面量 ≤ 4 KiB；编译后程序大小上限由实现定，但必须**确定性**（同样的 pattern 在任何机器上都编得出来或都编不出来） | 避免"我的机器能跑、服务器跑不了" |
| **可中断** | 正则扫描按每 64 KiB 输入记 1 条指令，计入执行预算 | 否则 `budget` / `deadline` 抓不住它 |
| **只接受字面量** | `pattern` 与 `Validate` 的规则值必须是字符串**字面量**，不接受 `{{ }}` | 运行期拼 pattern 等于间接 eval；动态构造需求走 `Function`，由宿主自担 |

### 7.2 允许的语法

| 构造 | 写法 |
|---|---|
| 字面量字符 | `abc` |
| 任意字符 | `.`（默认不匹配换行） |
| 字符类 | `[abc]`、`[^abc]`、`[a-z]`、`\d` `\D` `\w` `\W` `\s` `\S`、`\p{L}` 这类 Unicode 属性 |
| 量词 | `*` `+` `?` `{n}` `{n,}` `{n,m}`，及惰性形式 `*?` `+?` `??` |
| 分组 | `(...)`（捕获）、`(?:...)`（不捕获） |
| 选择 | `a|b` |
| 锚点 | `^` `$` `\b` `\z` |
| 内联标志 | `(?i)` 忽略大小写、`(?m)` 多行 `^`/`$`、`(?s)` `.` 匹配换行、`(?-u)` 关闭 Unicode 模式 |

> **写在 Hola 字符串里时反斜杠要双写**：`matches(s, "\\d+")`（源码里是
> `"\\d+"`）对应正则 `\d+`。这是 `types.md` §4 的字符串转义规则，不是正则的
> 第二套语法。

### 7.3 禁止的语法（编译期错误，不是运行期报错）

反向引用 `\1`、环视 `(?=)` `(?!)` `(?<=)` `(?<!)`、原子组 `(?>…)`、条件 `(?(1)…)`、
递归 `(?R)`、`\C`、`\G`、POSIX 字符类 `[[:alpha:]]`。

需要其中任何一项，说明这个校验复杂到该写 `Function`（§4 的逃生舱），而不是写一条更长的正则。

### 7.4 Unicode

- 默认 **Unicode 模式**：`\d` `\w` `\s` `\b` 按 Unicode 属性，`(?-u)` 可关；
- `(?i)` 做 **simple case folding**，与 §2 的 `upper`/`lower` 一致（`ß` 不折叠成 `ss`）；
- 字符类按**字符**匹配，不按字节。

### 7.5 编译时机与错误

| 场景 | 何时编译 | 失败 |
|---|---|---|
| `Property.pattern` / `Validate` 里的 `pattern` | **编译期**（字面量） | 编译期错误，带位置与稳定的错误码 |
| `matches(s, "…")` 且 pattern 是字面量 | 编译期 | 同上 |
| `matches(s, p)` 且 `p` 是运行期值 | 运行期，按 pattern 串做 LRU 缓存 | 运行期错误（`invalid pattern: …`） |

编译后的正则**按 pattern 字符串缓存**，同一条 pattern 不重复编译；缓存容量固定，
超出按 LRU 淘汰（不留"越跑越吃内存"的口子）。

### 7.6 跨端：客户端不跑正则

- 服务端用线性时间引擎（Rust `regex`），满足 §7.1；
- 客户端的 `RegExp` 是**回溯**引擎，跑不了同一套保证。所以定义：
  **客户端只跑简单层**（`required` / 长度 / `min` / `max` / `format`），
  `pattern` 与 `validate:` 只在服务端跑；
- 客户端拿到的是**错误码**（§8），不是"自己也判一遍"。

### 7.7 参照实现，以及与 POSIX 的差异

**语义参照物是 Rust `regex`**（后端是 `regex-automata` 的惰性 DFA / Pike VM）。
"线性时间"这个保证由它提供，不是由 POSIX 提供——**POSIX 只规定"匹配什么"，不规定
"多久"**，glibc 的实现照样会回溯。所以"POSIX 风格"和"线性时间"是两件无关的事。

| 方面 | POSIX ERE | 本规范（= Rust `regex`） |
|---|---|---|
| 匹配语义 | leftmost-**longest** | leftmost-**first** |
| `a\|ab` 匹配 `"ab"` | `"ab"` | `"a"` |
| 惰性量词 `*?` | 不存在（最长语义下无意义） | 允许 |
| 字符类 | `[[:alpha:]]`，**依赖 locale** | `\d` `\w` `\s` 是 Unicode 属性；`(?-u)` 关闭 |
| 畸形 pattern | 部分构造**未定义** | 确定的编译错误 |
| `^` / `$` | `REG_NEWLINE` 控制多行 | 默认整串；`(?m)` 多行；`\A` `\z` 绝对 |
| 反向引用 / 环视 | ERE 没有 / 没有 | 没有 / 没有（一致，这也是线性时间的前提） |
| 内联标志 `(?i)` | 没有 | 有 |

由此三条实际约束：

1. **不支持 POSIX 字符类** `[[:alpha:]]`（§7.3）。它依赖 locale，会破坏 §1 第 3 条
   "不依赖环境"。等价的写法是 Unicode 属性：`[[:alpha:]]` ≈ `\p{Alphabetic}`，
   `[[:digit:]]` ≈ `\p{Nd}`，`[[:space:]]` ≈ `\p{White_Space}`。
2. **不支持 `\Z`**：用 `\z`。`\Z` 在 Perl 里允许"末尾换行之前"，这会引入一个
   隐蔽的分支，而我们的 `pattern` 本来就是整体匹配。
3. **匹配语义不可配置**。底层 `regex-automata` 有 leftmost-longest 的开关，但规范按
   `regex` 暴露的 leftmost-first 写，并且**不承诺可切换**——否则同一份 `.hola`
   会因为引擎选项不同而算出不同结果，与"可审计"直接冲突。

### 7.8 错误码不要透传实现

`regex` 的错误字符串会随版本改文案，直接透传就等于让规范随依赖漂移。规范定义自己的
错误码，位置由编译器补：

| 错误码 | 何时 |
|---|---|
| `pattern_syntax` | pattern 编译失败（语法错、用了 §7.3 禁止的构造） |
| `pattern_too_long` | 字面量超过 4 KiB（§7.1） |
| `input_too_long` | 单次匹配输入超过 1 MiB（§7.1） |

成功匹配 / 不匹配都不是错误。运行期用 `matches()` 传入非法 pattern 时同样报
`pattern_syntax`，只是位置指向调用点而不是字面量。

## 8. 错误是代码，不是文案

校验失败（`Validate`，[builtin-objects.md](./builtin-objects.md) §5.3）产出的是**代码**：

```hola
// errors = { email: "email_format", password: "min_length" }
```

| 规则 | 产生的代码 |
|---|---|
| `required` | `required` |
| `min_length` / `max_length` | `min_length` / `max_length` |
| `min` / `max` | `min` / `max` |
| `format: "email"` | `email_format` |
| `pattern` | `pattern` |
| `validate: "is_strong_password"` | `is_strong_password`（函数名原样） |

文案由客户端映射（`packages/webclient-core/src/i18n.js` + `locales/`），
所以同一份 `.hola` 换语言不用改一行；服务端也不该在错误里塞中文。

## 9. 不进入值层的

| 不提供 | 理由 |
|---|---|
| lambda / 闭包 | 值必须可序列化；用具名 `Function` |
| 可变集合 / 原地修改 | 所有函数返回新值；HOLA 没有赋值 |
| 千分位、货币、百分比格式 | 显示层的 i18n，不是值语义 |
| locale 相关的大小写 / 排序 | 结果会随环境变，违反 §1 第 3 条 |
| `strftime` 语法 | 只保留 6 个 token（§6），不做第二个规格 |
| 时区数据库 | `datetime` 一律 UTC；要本地化交给显示层 |
| 二进制 / 字节串 | `types.md` §9 还没有这个类型 |

## 10. 落地顺序

按"解锁量 ÷ 成本"排，前两步不需要新类型、不需要新指令：

1. **字符串与集合的纯函数**（§2、§3）✅ —— 与现有 11 个同一层，已落地；
2. **`Validate` + 错误码 + 客户端 i18n 映射**（§8）——解锁表单；
3. **`format` 命名格式**（封闭清单 + 跨端语料）——这才让"不要写正则"成立；
4. **正则**（§7）✅ ——线性时间引擎、子集检查、字面量编译期校验已落地；
5. **日期 / 时间类型**（§6 + `types.md` §9.5）✅ —— 解析、比较、算术、
   `data_type` 与格式化已落地；`fn.now` / `fn.today` 仍留给宿主时钟；
6. **高阶函数**（§4）✅ —— 依赖 `Function`，已实现。

## 11. 相关文档

- [types.md](./types.md)：值类型、相等、显示、`is`/`as`、保留类型
- [expressions.md](./expressions.md)：运算、调用、`null` 传播
- [data-model.md](./data-model.md)：`Property` 上的约束（数据侧）
- [builtin-objects.md](./builtin-objects.md) §5.3：`Validate`（交互侧）
- [flow.md](./flow.md) §4：`Function` 与 `InvokeFunction`
