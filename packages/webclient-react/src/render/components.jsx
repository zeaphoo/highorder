/**
 * Render protocol → skins.
 *
 * `@highorder/webclient-core` emits plain, frozen nodes:
 *
 *   { kind: 'element', type: 'Card', props: {...}, children: [...] }
 *   { kind: 'text', text: 'Hello' }
 *
 * This module is the other half of that contract: one component per Hola UI
 * object, registered by the object's name. The registry is data, not code
 * paths, so a different component set can be dropped in wholesale — that is the
 * seam a second skin (or a testing set) plugs into:
 *
 *   <RenderTree node={tree} components={createComponentSet({ Card: MyCard })} />
 *
 * Every component receives `{ props, nodes, children, onAction }`:
 *   - `props`    the object's properties, straight from the tree,
 *   - `nodes`    the raw child nodes, for components that read structured
 *                children themselves (`DataTable` wants its `TableColumn`s),
 *   - `children` the same children already rendered,
 *   - `onAction` the single escape hatch for events (see `Button`).
 *
 * Not covered yet: `events`/`handlers` (they point into the VM, which this client
 * cannot reach yet) and the mobile-only containers (`Navbar`, `SideBar`, …).
 * Those fall through to `Unknown`, which renders its children rather than
 * swallowing the subtree. The full list is in docs/webclient.md §9.
 */

import { styleToCss } from './style.js'
import {
  Badge,
  Button,
  Chart,
  Field,
  Input,
  Menu,
  MenuItem,
  Panel,
  Progress,
  Select,
  Separator,
  StatusText,
  TableView,
  Tabs,
} from '../skin/index.jsx'

/* ── helpers ─────────────────────────────────────────────────────────── */

const css = (props) => styleToCss(props?.style)

const text = (props, key = 'text') => (props?.[key] == null ? null : String(props[key]))

/** `true`/absent both mean visible; Hola writes `visible: false` to hide. */
function visible(props) {
  return props?.visible !== false
}

function layout(direction) {
  return function Layout({ props, children }) {
    if (!visible(props)) return null

    return (
      <div
        className={direction === 'row' ? 'ho-row' : 'ho-col'}
        style={css(props)}
        data-ho={direction === 'row' ? 'Row' : 'Column'}
      >
        {children}
      </div>
    )
  }
}

/** Hola's `Tag.color` is a word, not a hex; map the ones the skins know. */
const TAG_TONES = {
  green: 'active',
  blue: 'scanning',
  amber: 'warning',
  orange: 'warning',
  yellow: 'warning',
  red: 'critical',
  grey: 'offline',
  gray: 'offline',
}

/* ── objects ─────────────────────────────────────────────────────────── */

function Page({ props, children }) {
  return (
    <div className="ho-page" style={css(props)} data-ho="Page">
      {children}
    </div>
  )
}

function Card({ props, children }) {
  if (!visible(props)) return null

  const title = text(props, 'title')
  const subTitle = text(props, 'sub_title')
  const body = text(props, 'text')

  return (
    <Panel
      title={title}
      actions={subTitle ? <span className="ho-eyebrow">{subTitle}</span> : null}
      style={css(props)}
    >
      {body ? <p className="ho-muted">{body}</p> : null}
      {children}
    </Panel>
  )
}

function Title({ props }) {
  if (!visible(props)) return null

  const level = Math.min(Math.max(Number(props?.level) || 1, 1), 6)
  const Tag = `h${level}`
  const subTitle = text(props, 'sub_title')

  return (
    <>
      <Tag className={`ho-title ho-title--${level}`} style={css(props)} data-ho="Title">
        {text(props, 'title')}
      </Tag>
      {subTitle ? <p className="ho-muted ho-eyebrow">{subTitle}</p> : null}
    </>
  )
}

function PlainText({ props }) {
  if (!visible(props)) return null
  return (
    <span style={css(props)} data-ho="PlainText">
      {text(props)}
    </span>
  )
}

function Paragraph({ props }) {
  if (!visible(props)) return null
  return (
    <p style={css(props)} data-ho="Paragraph">
      {text(props)}
    </p>
  )
}

function HolaStatusText({ props }) {
  if (!visible(props)) return null
  return (
    <StatusText label={text(props, 'label')} tone={props?.tone} style={css(props)}>
      {text(props)}
    </StatusText>
  )
}

function Divider({ props }) {
  if (!visible(props)) return null
  return <Separator label={text(props, 'label')} />
}

function HolaButton({ props, onAction }) {
  if (!visible(props)) return null

  const tags = Array.isArray(props?.style?.tags) ? props.style.tags : []
  const variant = tags.includes('primary')
    ? 'primary'
    : tags.includes('danger') || tags.includes('abort')
      ? 'danger'
      : 'ghost'

  // A button with an href is a link that looks like a button.
  if (props?.href) {
    return (
      <a
        className={`ho-btn ho-btn--${variant}`}
        href={props.href}
        target={props.open_new ? '_blank' : undefined}
        rel={props.open_new ? 'noreferrer' : undefined}
        style={css(props)}
      >
        {text(props)}
      </a>
    )
  }

  return (
    <Button
      variant={variant}
      disabled={props?.disable === true}
      style={css(props)}
      onClick={onAction ? () => onAction('Button', props) : undefined}
    >
      {text(props)}
    </Button>
  )
}

function Progressbar({ props }) {
  if (!visible(props)) return null

  let value = Number(props?.percent)
  if (!Number.isFinite(value)) {
    const total = Number(props?.total)
    value = total > 0 ? (Number(props?.value) / total) * 100 : 0
  }

  return <Progress value={value} label={text(props, 'label')} style={css(props)} />
}

function Tag({ props }) {
  if (!visible(props)) return null
  const tone = TAG_TONES[String(props?.color ?? '').toLowerCase()] ?? 'active'
  return (
    <Badge tone={tone} style={css(props)}>
      {text(props)}
    </Badge>
  )
}

function HolaInput({ props }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-field-${props.name}` : undefined

  return (
    <Field label={text(props, 'label')} hint={text(props, 'hint')} htmlFor={id} style={css(props)}>
      <Input
        id={id}
        name={props?.name}
        type={props?.password ? 'password' : 'text'}
        defaultValue={props?.value ?? props?.default ?? ''}
        placeholder={text(props, 'placeholder')}
      />
    </Field>
  )
}

function Textarea({ props }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-field-${props.name}` : undefined

  return (
    <Field label={text(props, 'label')} htmlFor={id} style={css(props)}>
      <textarea
        id={id}
        name={props?.name}
        className="ho-input"
        rows={Number(props?.rows) || 3}
        defaultValue={props?.value ?? props?.default ?? ''}
      />
    </Field>
  )
}

/**
 * `Dropdown` reads its options from `TextOption` children when the tree was
 * built that way, and from an `options` array when the host flattened it.
 */
function Dropdown({ props, nodes }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-field-${props.name}` : undefined
  const fromNodes = (nodes ?? [])
    .filter((node) => node.kind === 'element' && node.type === 'TextOption')
    .map((node) => ({ value: node.props?.value ?? node.props?.name, label: node.props?.label ?? node.props?.text }))
  const options = Array.isArray(props?.options) ? props.options : fromNodes

  return (
    <Field label={text(props, 'label')} htmlFor={id} style={css(props)}>
      <Select id={id} name={props?.name} defaultValue={props?.value ?? ''}>
        {options.map((option, index) => (
          <option key={String(option.value ?? index)} value={option.value ?? ''}>
            {option.label ?? String(option.value ?? '')}
          </option>
        ))}
      </Select>
    </Field>
  )
}

function TextOption({ props }) {
  return <option value={props?.value ?? props?.name ?? ''}>{props?.label ?? props?.text}</option>
}

function Checkbox({ props }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-check-${props.name}` : undefined

  return (
    <label className="ho-check" htmlFor={id} style={css(props)}>
      <input id={id} name={props?.name} type="checkbox" defaultChecked={props?.value === true} />
      <span>{text(props)}</span>
    </label>
  )
}

function Link({ props }) {
  if (!visible(props)) return null
  return (
    <a
      href={props?.target_url}
      target={props?.open_mode === 'new' ? '_blank' : undefined}
      rel={props?.open_mode === 'new' ? 'noreferrer' : undefined}
      style={css(props)}
      data-ho="Link"
    >
      {text(props)}
    </a>
  )
}

function IconText({ props }) {
  if (!visible(props)) return null
  return (
    <span className="ho-icon-text" style={css(props)} data-ho="IconText">
      {props?.icon ? (
        <span className="ho-icon" aria-hidden="true">
          {props.icon}
        </span>
      ) : null}
      {text(props)}
    </span>
  )
}

function BulletedList({ props }) {
  if (!visible(props)) return null
  const items = Array.isArray(props?.texts) ? props.texts : []
  return (
    <ul className="ho-list" style={css(props)} data-ho="BulletedList">
      {items.map((item, index) => (
        <li key={index}>{String(item)}</li>
      ))}
    </ul>
  )
}

function Image({ props }) {
  if (!visible(props)) return null
  return <img src={props?.image_url} alt={text(props, 'alt') ?? ''} style={css(props)} />
}

function Avatar({ props }) {
  if (!visible(props)) return null
  if (props?.image_src) {
    return <img className="ho-avatar" src={props.image_src} alt={text(props, 'label') ?? ''} />
  }
  const label = text(props, 'label') ?? text(props) ?? ''
  return (
    <span className="ho-avatar" title={label}>
      {label.slice(0, 2).toUpperCase()}
    </span>
  )
}

/**
 * The table is static here: the VM resolves `data: Query {…}` on the server and
 * the rows arrive as `props.rows`. Until that exists this renders the columns
 * and an honest empty state.
 */
function DataTable({ props, nodes }) {
  if (!visible(props)) return null

  const columns = (nodes ?? [])
    .filter((node) => node.kind === 'element' && node.type === 'TableColumn')
    .map((node) => ({ field: node.props?.field, label: node.props?.label ?? node.props?.field }))
  const rows = Array.isArray(props?.rows) ? props.rows : []

  return (
    <div className="ho-table-wrap" style={css(props)} data-ho="DataTable">
      <table className="ho-table">
        <thead>
          <tr>
            {columns.map((column) => (
              <th key={column.field}>{column.label}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.length === 0 ? (
            <tr>
              <td className="ho-table__empty" colSpan={Math.max(columns.length, 1)}>
                no rows
              </td>
            </tr>
          ) : (
            rows.map((row, index) => (
              <tr key={row.id ?? index}>
                {columns.map((column) => (
                  <td key={column.field}>{String(row[column.field] ?? '')}</td>
                ))}
              </tr>
            ))
          )}
        </tbody>
      </table>
    </div>
  )
}

/**
 * `TableView` is the static sibling of `DataTable`: columns and rows are props,
 * there is no query behind them, so nothing has to be resolved first.
 */
function HolaTableView({ props }) {
  if (!visible(props)) return null

  const show = props?.show ?? {}
  const columns = Array.isArray(props?.columns) ? props.columns : []
  const rows = Array.isArray(props?.rows) ? props.rows : []

  return (
    <TableView
      data-ho="TableView"
      columns={columns}
      rows={rows}
      showHeader={show.header !== false}
      style={css(props)}
    />
  )
}

/** Hola's `TabBar`: a list of destinations, one of them current. */
function TabBar({ props, onAction }) {
  if (!visible(props)) return null

  const tabs = (Array.isArray(props?.tabs) ? props.tabs : []).map((tab) => ({
    text: tab.text ?? tab.label ?? '',
    href: tab.href,
    active: tab.checked === true || tab.active === true,
    count: tab.count,
    disabled: tab.disable === true,
  }))

  return (
    <Tabs
      data-ho="TabBar"
      tabs={tabs}
      onSelect={(tab) => onAction?.('TabBar', tab)}
      style={css(props)}
    />
  )
}

/**
 * `Menu` is a disclosure with items. A `MenuItem` with `route`/`open_url` becomes
 * a link; anything else reports itself.
 */
function HolaMenu({ props, children }) {
  if (!visible(props)) return null

  return (
    <Menu data-ho="Menu" label={text(props, 'label') ?? 'menu'} style={css(props)}>
      {children}
    </Menu>
  )
}

function HolaMenuItem({ props, onAction }) {
  if (!visible(props)) return null

  const href = props?.open_url ?? props?.route
  return (
    <MenuItem
      text={text(props) ?? text(props, 'label')}
      href={typeof href === 'string' && href !== '' ? href : undefined}
      disabled={props?.disable === true}
      onSelect={() => onAction?.('MenuItem', props)}
    />
  )
}

/**
 * `Chart` has no Hola document yet; this is the v1 shape the client can draw:
 * `{ type: 'line' | 'bar', labels, series: [{ name, points }] }`.
 */
function HolaChart({ props }) {
  if (!visible(props)) return null

  return (
    <Chart
      data-ho="Chart"
      type={props?.type === 'bar' ? 'bar' : 'line'}
      labels={Array.isArray(props?.labels) ? props.labels : []}
      series={Array.isArray(props?.series) ? props.series : []}
      style={css(props)}
    />
  )
}

/** `TableColumn` only means something inside a `DataTable`. */
function TableColumn() {
  return null
}

/**
 * An object this client cannot draw yet. It still renders its children, so a
 * partly-supported tree loses the container and not the content.
 */
function Unknown({ node, children }) {
  return (
    <div data-ho-unknown={node.type} className="ho-unknown">
      {children}
    </div>
  )
}

/* ── the set ─────────────────────────────────────────────────────────── */

export const defaultComponents = {
  Page,
  Column: layout('column'),
  Row: layout('row'),
  Card,
  Title,
  PlainText,
  Paragraph,
  StatusText: HolaStatusText,
  Divider,
  Separator: Divider,
  Button: HolaButton,
  Progressbar,
  Tag,
  Input: HolaInput,
  Textarea,
  Dropdown,
  TextOption,
  Checkbox,
  Link,
  IconText,
  BulletedList,
  Image,
  Avatar,
  DataTable,
  TableColumn,
  TableView: HolaTableView,
  TabBar,
  Menu: HolaMenu,
  MenuItem: HolaMenuItem,
  Chart: HolaChart,
}

/** The default set with entries replaced or added; `undefined` removes one. */
export function createComponentSet(overrides = {}) {
  const set = { ...defaultComponents }

  for (const [type, component] of Object.entries(overrides)) {
    if (component === undefined) {
      delete set[type]
    } else {
      set[type] = component
    }
  }

  return set
}

export { Unknown }
