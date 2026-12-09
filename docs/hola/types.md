# 值类型（types）

本文定义 HOLA 的**值模型**：一个值可能是什么、怎么比较、怎么显示、怎么转换、
什么时候是 `null`。

- 语法（怎么写）见 [grammar.ebnf](./grammar.ebnf)；
- 运算与求值规则见 [expressions.md](./expressions.md)；
- 本文的行为都有可执行用例：`crates/highorder_core/tests/semantics/`，每个文件
  开头写着它期望的输出，`cargo test` 会跑。**改语义就改这里，两边一起改。**

> 这份文档只描述**语言里能写出来的**类型。VM 内部还有 `uint`、`char`、
> `tuple`、`range`、`type`、`iterator` 等表示（见 §8），它们已经实现但还没有
> 字面量或构造方式 —— 语言层还没有暴露，所以本文不把它们当作可用的值类型。

## 1. 一览

| 类型 | 字面量 / 来源 | 相等 | 真值（§2.1） | 显示 |
|---|---|---|---|---|
| `null` | `null`、缺失字段、缺失索引 | 只与 `null` 相等 | false | `null` |
| `bool` | `true` / `false` | 值 | 自身 | `true` / `false` |
| `int` | `42`、`-7`、`1_000` | 按数值（`1 == 1.0`） | `0` 为 false | 十进制，无小数点 |
| `float` | `3.5`、`1.0` | 按数值，IEEE 754 | `0.0` 为 false | 最短的十进制表示（§7.3） |
| `string` | `"abc"` / `'abc'` | 按内容 | `""` 为 false | 原文，不带引号 |
| `list` | `[1, 2]`、`[]` | 按元素逐项，深度 64 | 空列表为 false | `[1, "a", null]` |
| `object` | `locals: { a: 1 }` | 按键值集合，**键序无关** | 空对象为 false | `{"a": 1}` |
| 宿主对象 | 命令返回（未来） | 由宿主定义（§7.2） | 默认 true | 由宿主定义 |

不可写的类型（`uint`/`char`/`tuple`/`range`/`function`/`type`/`iterator`）见 §8。

## 2. `null`

### 2.1 真值

以下值在条件中为 false，其余为 true：

`null`、`false`、`0`、`0.0`、`""`、`[]`、`{}`。

`bool(x)` 就是这个规则；`is_empty(x)` 只对"有长度"的值成立。

### 2.2 传播

`null` 是一个普通的缺失值，不是错误。**算术、比较、索引、切片遇到 `null`
得 `null`**，不是报错：

```hola
{{ locals.missing + 1 }}        // null
{{ locals.missing < 1 }}        // null
{{ locals.missing[0] }}         // null
{{ locals.missing[0:2] }}       // null
{{ locals.missing?.a }}         // null（?. 与 . 目前同义）
{{ locals.missing ?? "x" }}     // "x"
```

例外：`==` / `!=` 永远作答（`null == null` 为 `true`，`null == 1` 为 `false`）；
`in` 里的 `null` 是"不在"（`null in []` 为 `false`）。

**缺失的根变量不是 `null`，是编译期错误**（`{{ nope }}` → `unknown variable`）；
只有对象上不存在的字段才是 `null`。

### 2.3 没有 undefined

只有一种"缺失"，就是 `null`。没有 `undefined`/`nil`/`None` 的另一层。

## 3. 数字

### 3.1 `int`

- 64 位有符号，范围 `-2^63 ..= 2^63-1`；
- 字面量允许 `_` 分隔（`1_000_000`），**不认指数与十六进制**：`1e3`、`0x10`
  是词法错误，不是"1"和"0"；
- **溢出是错误**，不环绕：

```hola
{{ 9223372036854775807 + 1 }}     // error: arithmetic overflow
{{ 2 ** 64 }}                     // error: arithmetic overflow
```

- 超出 64 位的字面量也是错误，不会悄悄变成浮点。

### 3.2 `float`

- IEEE 754 双精度（`f64`）；
- `NaN` 可以产生（宿主传入），遵循 IEEE：`NaN != NaN`、`-0.0 == 0.0`；
- 与 `int` 相遇时按数值比较与混合运算：`1 == 1.0`、`1 < 1.5`。

### 3.3 运算

| 运算 | 结果 |
|---|---|
| `+` `-` `*` | int×int → int（溢出报错）；任一是 float → float |
| `/` | **永远是真除法**：`7 / 2 == 3.5`，`6 / 3` 是 `2.0`（显示成 `2`） |
| `%` | 取余；`7 % 2 == 1` |
| `**` | 右结合：`2 ** 3 ** 2 == 512`；整数底数配非负整数指数得整数，否则 float |
| 除以 0 | 错误（`1 / 0`、`1.0 / 0.0`、`7 % 0` 都是 error: divide by zero） |
| 一元 `-` | `-2 ** 2 == -4`（比 `**` 松，等价 `-(2 ** 2)`） |

数字与字符串**不能隐式相加**：`1 + "a"` 是类型错误，要显式 `str(1) + "a"`。

## 4. 字符串

- Unicode 文本，不可变；
- **一切长度/索引/切片都按字符**：`len("héllo") == 5`、`"héllo"[1] == "é"`、
  `"héllo"[1:3] == "él"`；
- 索引越界是 `null`（不是错误）；负索引从末尾算；切片越界截断；
- 字节长度不是 `len`，目前没有暴露；
- 转义：`\n \r \t \v \b \f \a \\ \" \'`，其他 `\x` 就是 `x`；
- 单双引号等价；
- 比较按字典序（按字节序，即 UTF-8 序）；
- **还没有插值**：`"x=${y}"` 不是模板，就是字面文本（VM 有 `Format` 指令，
  语言层没接，见 §9）；
- 与数字一样不能隐式拼接（`"a" + 1` 是错误）。

## 5. 容器

### 5.1 `list`

- 有序、可重复、元素可以是任意类型（含 `null`）；
- `[1, 2]`；`[]` 空；逗号或换行分隔；**缺项是 `null`**：`[, 1]` 是两个元素；
- `+` 拼接两个列表；`len` 元素数；`[i]` 取元素（越界 `null`）；`[a:b]` 切片；
- 相等：元素逐个相等（深度上限 64，见 §7.1）。

### 5.2 `object`

- 从字符串键到值的映射，键序**不影响**相等；
- 只以属性值的形式出现：`{ a: 1, "b c": 2 }`；
- **表达式里还没有对象字面量**：`{{ { a: 1 } }}` 是语法错误，对象只能来自
  `locals`（这是 `language-spec.md` 里的"目标语法"）；
- 同名键重复是编译期错误（`duplicate property`）；
- `obj.key` 与 `obj["key"]` 等价；缺失键是 `null`；
- `len` 键数。

### 5.3 共享（重要）

值是**引用共享**的，不是深拷贝：

```hola
locals: { a: [1, 2], b: {{ locals.a }} }
```

`locals.a` 与 `locals.b` 是**同一个列表**。相等判断先比指针（同一个实例直接
相等，不下降），所以深层共享结构不会重复遍历。

语言层**没有赋值**，这是设计而不是缺口（[design.md](./design.md) §2）：绑定只在
声明处产生，`into:` 是唯一的重新绑定方式。所以"改一个看另一个变"在这版语言里
写不出来 —— 但这仍是语义的一部分，宿主对象（或将来任何会修改值的命令）必须
遵守它：同一个实例被放到两个位置时，它是一个值，不是两份。

### 5.4 深度上限

遍历值图（相等、显示、`in`）最多下降 **64 层**容器；第 65 层报
`MaxValueDepth` 而不是爆栈。超过上限的**显示**读作 `…`（显示不能返回错误）。
只有共享引用（同一个实例）才让一个循环图可显示。

## 6. 类型测试与转换

### 6.1 `is`

`value is 类型名` → `bool`。类型名不是表达式，是关键字后的一个名字：

```hola
{{ 1 is int }}          // true
{{ 1 is float }}        // false
{{ 1 is number }}       // true（int 也是 number）
{{ null is null }}      // true
{{ [1] is list }}       // true
{{ [1] is tuple }}      // false
```

可用的名字（别名为等价写法），与 `hola_bytecode::convert::TYPE_NAMES` 同一份：

```text
null
bool | boolean
int | integer
uint
float | number
char
string | str
list | array
tuple
object
range
function
iterator
```

**未知名字是编译期错误**（`1 is nope` → `unknown type name \`nope\``），不会
悄悄变成 `false`。

### 6.2 `as`

`value as 类型名` 是一次**转换**，失败即错误（与 `null` 传播不同）：

| 目标 | 规则 |
|---|---|
| `int` / `integer` | int 原样；float 截断（`2.9 as int` → `2`）；能解析成整数的字符串（`"42" as int`）；其他报错 |
| `float` / `number` | 只有数字；**数字字符串不转换**（`"1" as float` 是错误） |
| `string` / `str` | 任何值 → 显示形式（§7） |
| `bool` / `boolean` | 任何值 → 真值（§2.1） |

`as` 比乘除更紧（`1 + 1 as float` 是 `1 + (1 as float)`）。

### 6.3 函数形式的转换

`int(x)`、`float(x)`、`str(x)`、`bool(x)` 与 `as` 同一套规则（同一个实现）；
`abs`、`len`、`is_empty`、`join`、`clamp`、`round_to`、`coalesce` 见
[builtin-objects.md](./builtin-objects.md) §7。

## 7. 显示（`str` 与 ConsoleOut）

### 7.1 规则

| 值 | 显示 |
|---|---|
| `null` | `null` |
| `true` / `false` | `true` / `false` |
| `int` | 十进制 |
| `float` | 最短往返表示；**`3.0` 显示为 `3`** |
| `string` | 原文本，不带引号（嵌套在容器里时带引号并转义） |
| `list` | `[1, "a", null]`（元素间 `, `，字符串加引号） |
| `object` | `{"a": 1}`（键带引号，**按键排序**后输出） |
| 超过深度上限 | `…` |

因此 `str(3.0) == "3"`：**显示是给人看的，不保类型**。要区分 `3` 与 `3.0`
只能用 `is`。

对象的显示**按键排序**（`{ "b c": 2, a: 1 }` 显示成 `{"a": 1, "b c": 2}`）；
内部是 `HashMap`，它的遍历顺序每个进程都不一样，照它输出会让同一个程序两次运行
打印不同的文本。相等则不看顺序（§5.2）—— 显示是文本，相等是语义。

### 7.2 宿主对象

宿主注册的类型自己决定显示（`AnyObj` 的类型名 + 其 `Display`）。一个宿主类型
在报错里按它注册的名字出现（`ConsoleOut`、`HttpClient`…），不是 Rust 路径。

### 7.3 浮点的文本

浮点用最短的、能往返的十进制表示（Rust 的 `{}`）：`0.1 + 0.2` 显示
`0.30000000000000004` —— 这不是 bug，是 `f64` 的真实值。

## 8. 不可写的类型（VM 已有，语言未暴露）

这些在 VM 里有表示、有相等/迭代/协议实现，但**目前没有任何字面量或构造方式**
从 HOLA 代码到达它们。列出是为了让读代码的人知道 `is` 为什么认这些名字：

| 类型 | 状态 |
|---|---|
| `uint` | 表示存在，无字面量 |
| `char` | 表示存在；`string[i]` 目前给的是单字符串，不是 `char` |
| `tuple` | VM 有 `Tuple1..4`/`Tuple` 指令与相等/索引；语言无元组字面量（`(1, 2)` 是语法错误） |
| `range` | 有 `Range` 值与 `len`；语言无 `1..10` |
| `iterator` | 有 `IntoIter`/`IterNext`（`Foreach` 的前提） |
| `function` | 有函数值（P4）与闭包；语言还不能定义函数 |
| `type` | 有 `Type` 值（关联函数用） |
| 宿主类型 | `value.is::<T>()` 的类型擦除对象；`Fetch` 等命令的返回值 |

## 9. 还没有的类型

语言层**没有**、也没有对应表示的类型，写不了也转不出来：

- **日期/时间**：`fn.now()`/`fn.today()`/`DatetimeFormat` 是设计稿，没有时钟
  能力接入 `hola_system`；
- **定点小数**：没有；金额这类需要十进制精度的值只能用浮点（有精度问题）
  或整数按最小单位计；
- **二进制/字节串**：`Fetch as "bytes"` 也没有；
- **枚举/联合**：没有；
- **`null` 之外的空值**：没有 `undefined`；
- **赋值**：语言没有语句层（[design.md](./design.md) §2），绑定只在声明处与
  命令的 `into:` 产生；
- **字符串模板**：VM 有 `Kind::Format`，语言层没接（`${}` 写成字面文本）。

## 10. 怎么改这份文档

改一个语义要同步四处，缺一处就会有一段谎话：

1. 代码（`hola_bytecode::convert`/`value`、`hola_vm`、`hola_compiler`）；
2. 本文的表格或小节；
3. `crates/highorder_core/tests/semantics/` 里加一个用例（或改期望输出）；
4. 如果涉及语法，`grammar.ebnf` + `hola_parser/tests/syntax/` 也要动。
