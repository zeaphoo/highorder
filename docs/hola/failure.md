# 失败：默认中止，就地处理

本文定义**一次执行里出错之后发生什么**。

> 状态：**已实现**（`on_error` / `OnError` / `error` / `Assert` / `Raise`）。顶层失败
> 报告（§10）已在 HTTP/WS 的执行失败分支返回：`/_ho/api/call`、`/run`、`Service`、
> `Page` 事件与 WS call/reply；CLI 的控制台失败仍保持文本格式。

## 1. 默认语义：失败即中止

| 步骤 | 行为 |
|---|---|
| 一条命令失败 | 同一个列表 / 兄弟对象里**剩余的不执行** |
| 向上 | 交给最近的一层处理者；没有就**整条执行失败** |
| 回滚 | **没有**。已生效的步骤保持生效（要原子用 `Transaction`） |

这条默认是可预测的、也是刻意的：失败不会被悄悄吞掉，写代码的人不需要在每个调用点问
"它成没成"。**唯一的破例方式是显式写 `on_error`。**

## 2. 哪些失败能被处理

| 类 | 例子 | 可处理 |
|---|---|---|
| **输入不合法**（用户数据的问题） | `as date` / `as int` 解析失败、`matches` 的 pattern 非法、命令失败（校验 / 冲突 / 权限 / 目标不存在） | ✅ |
| **代码不合法**（我的 bug） | `1 + "a"`、`2 / 0`、参数个数不对 | ❌ |
| **执行级** | 预算、取消、超时、宿主 panic | ❌ |

分界线不是"在表达式里还是命令里"，而是**这是用户数据的问题，还是我代码的问题**。
`"2024-13-01" as date` 是前者，`1 + "a"` 是后者。

后两类不可处理，各有理由：

- 处理类型错误会把 bug 变成静默的数据损坏；
- 处理预算 / 取消会让"确定性预算"失效，也与 `Transaction` 已定的取消语义
  （只在**进入事务之前**生效）冲突（[data-objects.md](./data-objects.md) §4.3）。

`list[99]` 不在任何一列：越界返回 `null`（[expressions.md](./expressions.md) §5.5），
本来就不是失败。

## 3. `on_error`：对象级属性，和 `when` 同级

规则一句话：**处理器和它保护的东西同形。**

| 对象 | 体是什么 | `on_error` 的值 |
|---|---|---|
| 单条命令 | 一次执行 | 命令 / 命令列表 / `OnError` |
| `Branch` / `Each` | 命令列表 | 同上 |
| `Transaction` | 步骤清单（子对象或 `steps:`，**进入前求值**） | 同上 |
| `Program` / `Action` / `Page` / `Component` / `Modal` | 命令 | 同上（**这就是兜底**） |
| `Routine` | 命令（在调用者作用域里） | 同上 |
| **`Function`** | **一个表达式** | **一个表达式**（兜底值） |

```hola
// 单条命令
Save {
    to: "object.todo"
    value: { title: {{ locals.title }} }
    into: "row"
    on_error: ShowAlert { text: {{ error.code }} }          // 简写
}

// 整个程序：兜底
Program {
    Cmd1 { }
    Cmd2 { }

    on_error: OnError {
        rethrow: true
        ConsoleOut { text: {{ error.code + ": " + error.message }} }
    }
}

// 纯函数：兜底值
Function {
    name: "parse_date"
    locals: { text: "" }
    result: {{ locals.text as date }}
    on_error: {{ null }}
}
```

三种写法：**命令**（等价于只有一步）、**命令列表**（等价于只有一步的 `OnError`）、
**`OnError` 对象**（要 `when` / `rethrow` 时用）。与 `click:` 的两种写法同源
（[builtin-objects.md](./builtin-objects.md) §6.2）。

`Function` 只接受**裸表达式**：写 `OnError { … }` 是编译期错误（§6.1 解释原因）。

## 4. `OnError`

| 属性 | 必填 | 说明 |
|---|---|---|
| 子对象 | ✅ | 处理失败的**命令**，按文档顺序执行（就是它的主体，不需要 `steps:`） |
| `when` | | 只接满足条件的错误；不匹配 → **继续上抛**（不执行主体） |
| `rethrow` | | 处理完是否继续上抛，默认 `false` |

```hola
UpdateObject {
    name: "object.todo"
    object_id: {{ locals.id }}
    if_version: {{ locals.version }}
    value: { done: true }
    on_error: OnError {
        when: {{ error.code == "version_conflict" }}
        rethrow: false
        ShowAlert { text: "已被他人修改，请刷新" }
    }
}
```

## 5. `Assert`：故意失败

`on_error` 处理的是**可预期**的失败。反过来，代码里"我确信这里成立"的假设也需要一个
写法——不成立就是 bug。这就是 `Assert`。

```hola
Assert {
    condition: {{ !is_empty(locals.items) }}
    message: "items must not be empty when saving the cart"
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `condition` | ✅ | 表达式；为真 → 什么都不发生 |
| `message` | ✅ | 给人读的诊断。**必填**：线上出现"没有消息的断言"等于没有断言 |
| `code` | | 默认 `assert_failed`；要区分不同断言就写 `cart_empty` 这类稳定码 |
| `details` | | 可选对象，进失败报告 |

| 方面 | 规定 |
|---|---|
| 为真 | 什么都不发生；不产生值，不接受 `into:` |
| 为假 | **失败**，且**不可被 `on_error` 捕获** |
| 失败码 | `assert_failed`（或自定义 `code`） |
| 报告 | 带文件 / 行 / 列与调用栈（§10） |

### 5.1 为什么不可捕获

断言检查的是**内部不变量**，属于 §2 的第二类（"我的 bug"）。能被捕获就等于允许代码在
"确信不成立"的状态下继续跑：坏数据会活得更久、炸得更远，而且离真正的错误点更远。

所以它取代的是 `panic!` / `debug_assert!`，不是 `throw`。四种需求各归各位：

| 想做的事 | 用 | 能恢复吗 |
|---|---|---|
| 用户填错了 | `Validate` → 错误码 → `Branch`（[builtin-objects.md](./builtin-objects.md) §5.3） | ✅ 正常分支 |
| 某一步可能失败（冲突 / 权限 / 不存在） | `on_error`（§3） | ✅ |
| 条件不满足就别做后面 | `Branch`（[flow.md](./flow.md) §2.3） | ✅ |
| **不变量被破坏** | **`Assert` → 中止 + 诊断** | ❌ 刻意不恢复 |

### 5.2 不做 debug-only 断言

`debug_assert!` 那种"发布构建里消失"的做法不做：同一份 `.hola` 在不同构建下行为不同，
与"可审计"直接冲突（同 [serve.md](./serve.md) §2 拒绝条件编译的理由）。断言的代价只是
一次比较。

`Assert` 上写 `when` 是合法的（统一规则），但语义是"条件为假时连断言都不跑"——没有理由
这么写。

## 6. `error` 根变量

只在 `on_error` 体内存在——和 `it` 只在 `Each` / `Foreach` 体里存在是同一条规则
（[expressions.md](./expressions.md) §6.2）。别处写 `error` 仍是 `unknown variable`。

| 字段 | 类型 | 说明 |
|---|---|---|
| `code` | `string` | 稳定错误码（§9），客户端据此决定"提示 / 重试 / 跳转" |
| `message` | `string` | 诊断用，**不直接显示给用户**（文案在 i18n，与 `Validate` 同理） |
| `command` | `string` | 失败的命令名；`Transaction` 还带 `step`。表达式失败时是出错的操作（`as date`、`matches`） |
| `details` | `object` | 可选，宿主 / 命令定义（字段级错误放这里） |

### 6.1 为什么 `Function` 只接受表达式

纯函数没有"后续命令"可跑，也没有"继续上抛"的选择余地：要么给一个兜底值，要么就中止。
所以它的处理器只能是**值**，这是"同形"规则的推论，不是特例。

## 7. 冒泡与作用域

| 情况 | 行为 |
|---|---|
| 命令没有 `on_error` | 向上抛，交给最近的 `on_error` |
| 处理成功（`rethrow: false`） | 该命令算**已完成**；继续执行兄弟命令 / 循环的下一项 |
| `when` 不匹配 | 不处理，继续上抛 |
| `rethrow: true` | 跑完主体后继续上抛（`error` 仍是同一个） |
| 处理体自己失败 | **不再进自己**（防死循环），直接上抛 |
| 失败命令的 `into:` | **不写入**（没有值就没有值，与"命令没有返回值"不同） |
| 嵌套 | 最近的那一层接；内层接住后外层看到的是成功 |

容器上的 `on_error` 接的是**整个体**里的失败，所以一次循环里每项失败各跑一次处理体，
然后继续下一项：

```hola
Each {
    over: {{ locals.rows }}
    CreateObject { name: "object.todo" value: {{ it }} }
    on_error: ConsoleOut { text: {{ "skipped " + error.details.key }} }
}
```

两处**不能**写 `on_error`：

| 位置 | 原因 |
|---|---|
| `Transaction` 的步骤里 | 整份步骤清单在进入事务前就求值完了（[data-objects.md](./data-objects.md) §4.2），没有"运行到这一步"可言；要接事务失败，挂在 `Transaction` 自己身上 |
| `when` / `on_error` 的 `when` 里 | 它们是表达式，不是命令 |

## 8. 兜底层级

| 层级 | 兜底写法 |
|---|---|
| 一条命令 | 它自己的 `on_error` |
| 一段命令 | 容器（`Branch` / `Each` / `Transaction`）的 `on_error` |
| 一个动作 / 页面 / 程序 | `Action` / `Page` / `Program` 的 `on_error` |
| 一个纯函数 | `Function.on_error` 的兜底值 |
| 整台服务 | 没有语言层的东西：最外层对象没有 `on_error`，执行就失败，由宿主决定 HTTP 500 |

**没有单独的"全局 handler"对象**：最外层对象自己的 `on_error` 就是全局兜底。这条是
刻意的——多一个 `App { on_error: … }` 就多一层"到底哪个先跑"的问题。

## 9. 错误码

| 通用码 | 含义 | 客户端典型处理 |
|---|---|---|
| `validation` | 数据不合 `Shape`（[data-model.md](./data-model.md) §2） | 标红字段（`details` 带字段名） |
| `not_found` | 目标不存在 | 提示 + 刷新 |
| `version_conflict` | `if_version` 不符 | 提示"已被他人修改" + 重载 |
| `permission_denied` | 宿主拒绝 | 提示无权限 / 跳登录 |
| `network` | 外部系统失败 | 可重试提示 |
| `host` | 其它宿主错误 | 通用提示 |
| `no_route` | 没有匹配的 `Page`（或 `valid` 不满足） | 404 空状态 |
| `stale_page` | 请求带的 `revision` 比服务端旧 | 重发一次 `GET`，**不重试那次事件** |
| `no_handler` | 对象上没有该事件 | 静默（dev 模式报诊断） |
| `protocol_mismatch` | 信封/树版本或形状不合法 | 拒收，不画半棵树 |

后四个是页面层的（[page.md](./page.md) §8），属于同一套码：语形一样，都走 `error.code`。

宿主 / 命令可以用**点分码**（`shop.quota_exceeded`），与 `Function` 的点分命名一致
（[modules.md](./modules.md) §4）。语言不解释自定义码，客户端自行映射。

`code` 是跨端契约，所以：**不许改已有码的含义**；要改就加新码。文案永远在客户端
（[values.md](./values.md) §8 是同一套做法）。

## 10. 失败报告（顶层）

可预期的失败被 `on_error` 处理掉之后，剩下的需要一个形状——这是"查处错误"的第三个入口
（前两个是 `error` 对象与 `Assert`）。

```json
{
  "code": "assert_failed",
  "message": "items must not be empty when saving the cart",
  "command": "Assert",
  "location": { "file": "pages/cart.hola", "line": 42, "column": 5 },
  "details": { "count": 0 },
  "trace": ["Program.shop", "InvokeAction.checkout"]
}
```

| 字段 | 说明 |
|---|---|
| `code` | 与 `error.code` **同一份封闭清单**（§9）；不可捕获的失败另有 `assert_failed` 等 |
| `message` | 诊断，**不直接给用户看**（文案在 i18n） |
| `command` | 失败的对象名；`Transaction` 带 `step`，表达式失败时是出错的操作（`as date`） |
| `location` | 编译期写进字节码的 span（多文件要带 file id，见 [modules.md](./modules.md) §8） |
| `details` | 可序列化对象，缺省省略 |
| `trace` | **只在报告里**：`error` 要跨端、要稳定，不带调用栈 |

两条规矩：

- **`code` 原样透出**：宿主决定 HTTP 状态码，但不能改写 `code`，否则客户端的分支就失效；
- **`location` 必须来自编译期**，不是运行期猜的——位置不准的报错比没有报错更费时间。

实现：`highorder_core::failure::FailureReport` 从 `VmError` 生成；`/_ho/api/call` 与 WS
把报告放在 `error` 成员里，`/run`、`Service`、`Page` 事件把报告放在 `{ "error": … }`。
预算/取消/不支持没有源码位置，仍用 `{ code: "host", message }` 形状。

## 11. 与其它对象的关系

| 对象 | 失败怎么表达 |
|---|---|
| `Fetch` | 每源 `{ status, body }` / `{ error }`，**从不失败**（[data-objects.md](./data-objects.md) §2.3） |
| `Validate` | `{ 字段: 错误码 }`，**从不失败**（[builtin-objects.md](./builtin-objects.md) §5.3） |
| `Assert` | 制造一次**不可捕获**的失败（§5），属于「我的 bug」那一类 |
| `Attempt`（**不做**） | 见 §12 |
| `Transaction` | 失败即命令失败 → 可被外层 `on_error` 接住；事务内不提交 |
| `Branch` | 由条件决定走向；**不处理失败**（条件为假不是失败） |
| `Shape` | 违反即命令失败（`Save` / `Update` / `CreateObject` / `UpdateObject`）→ 可接 |
| 其它命令 | 失败 = 中止；外面没有 `on_error` 就是整条执行失败 |

**`Validate` 的失败不是命令失败**：它返回错误码（值），所以用 `Branch` 判断，
不用 `on_error`。这条边界最容易搞混，写在这里。

## 12. 不做

| 不做 | 理由 |
|---|---|
| `try` / `catch` 块 | 语句形状；`on_error` 是属性，不是块 |
| `Attempt`（把失败包成 `{ ok, value }`） | 把**成功路径**也改了：每一步都要问 `ok`，而"失败即中止"是这门语言的重要语义。`on_error` 只改失败路径 |
| `throw` / `Fail` / `raise` | 故意失败用 `Assert`（§5，不可捕获）；"处理一半仍要上抛"用 `rethrow: true`；"后面的别做"用 `Branch` |
| `retry:` | 要定义退避与幂等，先不做；临时用 `Action` 自递归（允许） |
| 全局 handler 对象 | 最外层对象的 `on_error` 已经是兜底 |
| 忽略错误 | 没有这种写法。不写 `on_error` 就是整条失败，语义明确 |
| 处理预算 / 取消 / 类型错误 | §2 |

## 13. 落地：编译器与 VM 需要什么

`on_error` 是一个**受保护区域**，编译器把它编成三明治：

```text
PushHandler handler_label      ; 记录当前位置（栈顶、帧）
<被保护的命令>
PopHandler
Jump end
handler_label:                 ; 到这里时 handler 已经弹出
<处理体（error 已在约定槽里）>
[Raise error_slot]             ; 仅当 rethrow: true
end:
```

| 需要 | 说明 |
|---|---|
| `PushHandler { label, out }` / `PopHandler` | 已实现：区域式 handler，`out` 是 `error` 对象落地的槽位 |
| `Raise { addr }` | 已实现：`rethrow: true` 把槽里的 `error` 重新变成失败 |
| 错误 → 值 | 需要把宿主错误 / 表达式错误转成 `error` 对象（`code` / `message` / `command` / `details`） |
| 只截获 §2 第一类 | 预算、取消、panic 不走 handler 路径，直接中止 |
| 栈恢复 | 跳到 handler 时把值栈截到保护点（帧保留，`locals` 不丢） |

`on_error` 在**编译期**决定跳转标号，运行期没有"查找提示"这一步；`error` 是普通对象值，
所以它天然可序列化、可 `into:`、可以传给 `Action`。

## 14. 相关文档

- [flow.md](./flow.md)：分支、循环、函数（`when` / `Branch` / `Each` / `Function`）
- [expressions.md](./expressions.md) §6.2：根变量与绑定位（`it`、`error`）
- [builtin-objects.md](./builtin-objects.md) §5.3：`Validate`（返回错误码，不是失败）
- [data-objects.md](./data-objects.md)：`patch`、失败与返回、`Transaction`
- [data-model.md](./data-model.md) §2：`Shape` 的约束（违反即命令失败）
- [values.md](./values.md) §8：错误码与 i18n
