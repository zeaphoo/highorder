# 默认 Hola UI Object 参考

> 本文列出 HighOrder 运行时默认的界面对象、常用属性和样式。
> 语法、核心对象、数据对象和内置函数见 [builtin-objects.md](./builtin-objects.md)。
>
> 状态：**对象名已实现，视觉映射覆盖 56 个对象**。Page golden 实际产出的 38 个
> UI 名称都有 React 注册组件（`packages/webclient-react/src/render/components.jsx`），
> 不会落到 `Unknown`。`Qrcode` 画真实二维码矩阵，`Clock` 使用页面注入的
> `time`/`now`（没有时读浏览器时钟），`DataTable` 支持排序/分页/选择，表单对象
> 通过 `onAction` 报告值；像素细节仍由主题包决定。
>
> **界面对象的子对象直接写在对象体内**，不通过 `elements:` 属性：
>
> ```hola
> Card {
>     Title { title: "Open work" }
>     PlainText { text: "three items" }
> }
> ```

## 1. 界面容器对象

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `Column` | `locals`、`style` | 纵向布局；子对象直接写 |
| `Row` | `locals`、`style` | 横向布局；子对象直接写 |
| `Card` | `title`、`sub_title`、`text`、`image_src`、`locals`、`show_border`、`style` | 卡片；子对象直接写 |
| `CardSwiper` | `title`、`style` | 横向滑动卡片；子对象直接写；有前后箭头与 snap 滚动 |
| `Header` | `style` | 页头；子对象直接写，具名槽位 `start`/`end`/`left`/`right` 由渲染器解释 |
| `Footer` | 同 `Header` | 页脚 |
| `Navbar` | `title`、`show_back`、`show_home`、`show_profile`、`collapsible`、`open`、`style` | 顶部导航；子对象直接写；移动端有折叠按钮 |
| `SideBar` | `locals`、`collapsible`、`open`、`style` | 侧边栏；子对象直接写；移动端可折叠 |
| `Menu` | `label`、`icon`、`style` | 下拉菜单；子对象是 `MenuItem` |
| `MenuItem` | `label`、`text`、`icon`、`visible`、`disable`、`disable_text`、`events`、`route`、`open_url`、`open_modal` | 菜单项 |
| `NavMenu` | — | 导航菜单列表；子对象直接写 |
| `Toolbar` | `style` | 工具栏；子对象直接写，具名槽位 `start`/`end` |
| `TabBar` | `tabs`（`text`、`href`、`checked`）、`style` | 标签栏 |
| `ActionBar` | `style` | 动作栏；子对象直接写 |
| `PopupMenu` | `icon` | 弹出菜单；子对象是 `MenuItem` |
| `DataTable` | `data`（`Query`）、`rows`、`paginator`、`page_size`、`sort`、`selectable`、`style` | 数据表格；子对象是 `TableColumn`；列可排序、可翻页、可选中 |
| `TableColumn` | `field`、`label`、`sortable`、`style` | 表格列；`sortable: true` 时表头可点击排序 |
| `TableView` | `columns`、`rows`、`show`（`header`、`inner_column`、`inner_row`） | 静态表格 |
| `Divider` / `Separator` | `visible`、`style` | 分隔线 |

## 2. 内容展示对象

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `PlainText` | `text`、`visible`、`style` | 纯文本 |
| `Title` | `title`、`sub_title`、`level`、`style` | 标题 |
| `Paragraph` | `text`、`align`、`isRich`、`style` | 段落 |
| `AnnotationText` | `text`、`annotation`、`style` | 带注解文本 |
| `StatusText` | `label`、`text`、`style` | 状态文本 |
| `BulletedList` | `texts`、`style` | 无序列表 |
| `Link` | `text`、`target_url`、`open_mode`、`style` | 链接 |
| `Image` | `image_url`、`size`、`style` | 图片 |
| `Video` | `video_url`、`video_type`、`poster_url`、`autoplay`、`muted`、`width`、`height`、`style` | 视频 |
| `Icon` | `icon`、`style` | 图标 |
| `IconText` | `icon`、`text`、`style` | 图标 + 文本 |
| `IconNumber` | `icon`、`number` | 图标 + 数字 |
| `IconTitle` | `icon`、`count` | 图标 + 标题 |
| `IconNumberText` | `icon`、`number`、`maxDigits` / `max_digits` | 图标 + 数字文本 |
| `IconNumberButton` | `icon`、`number`、`maxDigits`、`size`、`minClickDuration` | 带角标按钮 |
| `IconButton` | `icon`、`disable`、`size`、`events` | 图标按钮 |
| `StarRating` | `rating` | 星级 |
| `Avatar` | `image_src`、`label` / `text`、`style` | 头像 |
| `Tag` | `text`、`color`、`style` | 标签 |
| `Progressbar` | `percent`、`value`、`total`、`width_size`、`style` | 进度条 |
| `Clock` | `time`（注入值）、`now`、`timezone`、`show_date`、`style` | 时钟；有 `time`/`now` 时不读浏览器时钟 |
| `Qrcode` | `code`、`size`、`level`、`error_correction`、`text`、`style` | 二维码；渲染 SVG 矩阵 |
| `Hero` | `title`、`text`、`image_src`、`style` | 首屏区域 |
| `Logo` | `text`、`image_src`、`style` | Logo |

## 3. 输入对象

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `Button` | `text`、`icon`、`href`、`open_new`、`disable`、`events`、`handlers`、`action`、`args`、`open_modal`、`style` | 按钮 |
| `Input` | `name`、`label`、`value`、`password`、`default`、`validate`、`events` | 单行输入 |
| `Textarea` | `name`、`label`、`value`、`rows`、`validate`、`events` | 多行输入 |
| `Dropdown` | `name`、`label`、`value`、`options`、`validate`、`events` | 下拉选择 |
| `MultiSelect` | `name`、`label`、`values`、`options`、`chips`、`events` | 多选 |
| `Checkbox` | `name`、`text`、`value`、`check_strike`、`events`、`handlers` | 复选框 |
| `InputSwitch` | `name`、`text`、`value`、`events` | 开关 |
| `Calendar` | `name`、`label`、`value`、`default`、`events` | 日期选择 |
| `TextOption` | `label`、`name`、`value` | 下拉选项 |
| `ElementOption` | `name`、`element` | 自定义选项 |

两条跨对象的规则（[page.md](./page.md) §4）：

- **能触发 `events` 的对象可以带 `meta`**：值在渲染时求值（能用 `it`/`it_index`），
  事件时原样回传。显式写，**不继承**；
- **有 `events` 的对象必须有 `name`**，它在页面内唯一，客户端只回这个名字。

输入对象的 `name` 同时是它在 `values` 里的键；渲染时服务端还会写入 `props.error`
（错误码，文案在客户端，[page.md](./page.md) §3.3）。

## 4. Style 对象

`style` 是自由属性对象，常用键：

| 键 | 说明 |
|---|---|
| `size` | 尺寸等级 |
| `size_hint` | 布局占比/权重 |
| `tags` | 样式标签，如 `["full"]`、`["status"]`、`["outlined"]` |
| `justify` | 主轴对齐，如 `start`、`center`、`space-between` |
| `align` | 交叉轴对齐，如 `start`、`center` |
| `content_tags` | 内容区域样式标签 |
| `padding` / `margin` | 内边距/外边距 |
| `color` / `background` | 颜色/背景 |
| `width` / `height` | 尺寸 |
| `border` / `shadow` | 边框/阴影 |

```hola
Card {
    style: {
        size_hint: 2
        tags: ["full"]
    }
}
```

## 5. 相关文档

- [language-spec.md](./language-spec.md)：语法
- [expressions.md](./expressions.md)：表达式规范
- [builtin-objects.md](./builtin-objects.md)：核心对象、数据对象、命令对象、内置函数
- [query-objects.md](./query-objects.md)：查询与模板对象
