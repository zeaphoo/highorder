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

import { useMemo, useRef, useState } from 'react'
import QRCode from 'qrcode'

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

/** Report a form value without pretending the VM has already seen it. */
function emitValue(onAction, type, props, value) {
  if (!onAction) return
  onAction(type, { ...props, value, name: props?.name })
}

function useTableSort(initial) {
  const [sort, setSort] = useState(initial ?? null)
  const toggle = (field) => {
    setSort((current) => {
      if (!current || current.field !== field) return { field, direction: 'asc' }
      if (current.direction === 'asc') return { field, direction: 'desc' }
      return null
    })
  }
  return [sort, toggle]
}

function sortedRows(rows, sort) {
  if (!sort) return rows
  const factor = sort.direction === 'desc' ? -1 : 1
  return [...rows].sort((left, right) => {
    const a = left?.[sort.field]
    const b = right?.[sort.field]
    if (a == null && b == null) return 0
    if (a == null) return 1
    if (b == null) return -1
    if (typeof a === 'number' && typeof b === 'number') return (a - b) * factor
    return String(a).localeCompare(String(b)) * factor
  })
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

function HolaInput({ props, onAction }) {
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
        onChange={(event) => emitValue(onAction, 'Input', props, event.target.value)}
      />
    </Field>
  )
}

function Textarea({ props, onAction }) {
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
        onChange={(event) => emitValue(onAction, 'Textarea', props, event.target.value)}
      />
    </Field>
  )
}

/**
 * `Dropdown` reads its options from `TextOption` children when the tree was
 * built that way, and from an `options` array when the host flattened it.
 */
function Dropdown({ props, nodes, onAction }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-field-${props.name}` : undefined
  const fromNodes = (nodes ?? [])
    .filter((node) => node.kind === 'element' && node.type === 'TextOption')
    .map((node) => ({ value: node.props?.value ?? node.props?.name, label: node.props?.label ?? node.props?.text }))
  const options = Array.isArray(props?.options) ? props.options : fromNodes

  return (
    <Field label={text(props, 'label')} htmlFor={id} style={css(props)}>
      <Select
        id={id}
        name={props?.name}
        defaultValue={props?.value ?? ''}
        onChange={(event) => emitValue(onAction, 'Dropdown', props, event.target.value)}
      >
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

function Checkbox({ props, onAction }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-check-${props.name}` : undefined

  return (
    <label className="ho-check" htmlFor={id} style={css(props)}>
      <input
        id={id}
        name={props?.name}
        type="checkbox"
        defaultChecked={props?.value === true}
        onChange={(event) => emitValue(onAction, 'Checkbox', props, event.target.checked)}
      />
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
function DataTable({ props, nodes, onAction }) {
  if (!visible(props)) return null

  const columns = (nodes ?? [])
    .filter((node) => node.kind === 'element' && node.type === 'TableColumn')
    .map((node) => ({
      field: node.props?.field,
      label: node.props?.label ?? node.props?.field,
      sortable: node.props?.sortable === true || node.props?.sort === true,
    }))
  const rows = Array.isArray(props?.rows) ? props.rows : []
  const pageSize = Math.max(0, Number(props?.page_size ?? props?.pageSize) || 0)
  const [sort, toggleSort] = useTableSort(props?.sort ?? null)
  const [page, setPage] = useState(0)
  const [selected, setSelected] = useState(() => new Set())

  const ordered = sortedRows(rows, sort)
  const pageCount = pageSize > 0 ? Math.max(1, Math.ceil(ordered.length / pageSize)) : 1
  const currentPage = Math.min(page, pageCount - 1)
  const visibleRows = pageSize > 0
    ? ordered.slice(currentPage * pageSize, currentPage * pageSize + pageSize)
    : ordered

  const selectable = props?.selectable === true
  const toggleRow = (row, index) => {
    const key = row?.id ?? row?._id ?? index
    setSelected((current) => {
      const next = new Set(current)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      onAction?.('DataTable', { ...props, selected: [...next], row })
      return next
    })
  }

  return (
    <div className="ho-table-wrap" style={css(props)} data-ho="DataTable">
      <table className="ho-table">
        <thead>
          <tr>
            {selectable ? <th className="ho-table__select" aria-label="select" /> : null}
            {columns.map((column) => (
              <th
                key={column.field}
                aria-sort={
                  sort?.field === column.field
                    ? sort.direction === 'asc'
                      ? 'ascending'
                      : 'descending'
                    : undefined
                }
              >
                {column.sortable ? (
                  <button
                    type="button"
                    className="ho-table__sort"
                    onClick={() => {
                      toggleSort(column.field)
                      onAction?.('DataTable.sort', { ...props, field: column.field })
                    }}
                  >
                    {column.label}
                    {sort?.field === column.field ? (sort.direction === 'asc' ? ' ▲' : ' ▼') : ''}
                  </button>
                ) : (
                  column.label
                )}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {visibleRows.length === 0 ? (
            <tr>
              <td className="ho-table__empty" colSpan={Math.max(columns.length + (selectable ? 1 : 0), 1)}>
                no rows
              </td>
            </tr>
          ) : (
            visibleRows.map((row, index) => {
              const key = row?.id ?? row?._id ?? index
              return (
                <tr key={key} data-selected={selected.has(key) ? 'true' : undefined}>
                  {selectable ? (
                    <td className="ho-table__select">
                      <input
                        type="checkbox"
                        checked={selected.has(key)}
                        onChange={() => toggleRow(row, index)}
                      />
                    </td>
                  ) : null}
                  {columns.map((column) => (
                    <td key={column.field}>{String(row[column.field] ?? '')}</td>
                  ))}
                </tr>
              )
            })
          )}
        </tbody>
      </table>
      {pageSize > 0 && ordered.length > pageSize ? (
        <div className="ho-table__pages">
          <button type="button" disabled={currentPage === 0} onClick={() => setPage(currentPage - 1)}>
            ‹
          </button>
          <span>
            {currentPage + 1} / {pageCount}
          </span>
          <button
            type="button"
            disabled={currentPage >= pageCount - 1}
            onClick={() => setPage(currentPage + 1)}
          >
            ›
          </button>
        </div>
      ) : null}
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

function Header({ props, children }) {
  if (!visible(props)) return null
  return (
    <header className="ho-header" style={css(props)} data-ho="Header">
      {children}
    </header>
  )
}

function Footer({ props, children }) {
  if (!visible(props)) return null
  return (
    <footer className="ho-footer" style={css(props)} data-ho="Footer">
      {children}
    </footer>
  )
}

function Navbar({ props, children }) {
  if (!visible(props)) return null
  const [open, setOpen] = useState(props?.open === true)
  const collapsible = props?.collapsible !== false

  return (
    <nav className="ho-navbar" style={css(props)} data-ho="Navbar" data-open={open ? 'true' : 'false'}>
      <div className="ho-navbar__bar">
        {text(props, 'title') ? <span className="ho-navbar__title">{text(props, 'title')}</span> : null}
        {collapsible ? (
          <button
            type="button"
            className="ho-navbar__toggle"
            aria-expanded={open}
            onClick={() => setOpen((value) => !value)}
          >
            ☰
          </button>
        ) : null}
      </div>
      <div className="ho-navbar__items">{children}</div>
    </nav>
  )
}

function SideBar({ props, children }) {
  if (!visible(props)) return null
  const [open, setOpen] = useState(props?.open === true)
  return (
    <aside className="ho-sidebar" style={css(props)} data-ho="SideBar" data-open={open ? 'true' : 'false'}>
      {props?.collapsible ? (
        <button type="button" className="ho-sidebar__toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? '×' : '☰'}
        </button>
      ) : null}
      <div className="ho-sidebar__items">{children}</div>
    </aside>
  )
}

function Toolbar({ props, children }) {
  if (!visible(props)) return null
  return (
    <div className="ho-toolbar" role="toolbar" style={css(props)} data-ho="Toolbar">
      {children}
    </div>
  )
}

function ActionBar({ props, children }) {
  if (!visible(props)) return null
  return (
    <div className="ho-actionbar" role="toolbar" style={css(props)} data-ho="ActionBar">
      {children}
    </div>
  )
}

function CardSwiper({ props, children }) {
  if (!visible(props)) return null
  const track = useRef(null)
  const move = (direction) => {
    const node = track.current
    if (!node) return
    node.scrollBy({ left: direction * Math.max(240, node.clientWidth * 0.8), behavior: 'smooth' })
  }
  return (
    <div className="ho-swiper" style={css(props)} data-ho="CardSwiper">
      <button type="button" className="ho-swiper__arrow" onClick={() => move(-1)} aria-label="previous">
        ‹
      </button>
      <div className="ho-swiper__track" ref={track}>
        {children}
      </div>
      <button type="button" className="ho-swiper__arrow" onClick={() => move(1)} aria-label="next">
        ›
      </button>
    </div>
  )
}

function NavMenu({ props, children }) {
  if (!visible(props)) return null
  return (
    <nav className="ho-navmenu" style={css(props)} data-ho="NavMenu">
      {children}
    </nav>
  )
}

function PopupMenu({ props, children }) {
  if (!visible(props)) return null
  return (
    <details className="ho-popup" style={css(props)} data-ho="PopupMenu">
      <summary>{text(props, 'label') ?? text(props, 'icon') ?? 'menu'}</summary>
      {children}
    </details>
  )
}

function AnnotationText({ props }) {
  if (!visible(props)) return null
  return (
    <p className="ho-annotation" style={css(props)} data-ho="AnnotationText">
      <span>{text(props)}</span>
      {text(props, 'annotation') ? (
        <span className="ho-annotation__note">{text(props, 'annotation')}</span>
      ) : null}
    </p>
  )
}

function Icon({ props }) {
  if (!visible(props)) return null
  return (
    <span className="ho-icon" aria-hidden="true" style={css(props)} data-ho="Icon">
      {text(props, 'icon')}
    </span>
  )
}

function IconNumber({ props }) {
  if (!visible(props)) return null
  return (
    <span className="ho-icon-number" style={css(props)} data-ho="IconNumber">
      <Icon props={props} />
      <span>{text(props, 'number')}</span>
    </span>
  )
}

function IconTitle({ props }) {
  if (!visible(props)) return null
  return (
    <span className="ho-icon-title" style={css(props)} data-ho="IconTitle">
      <Icon props={props} />
      <span>{text(props, 'title')}</span>
      {props?.count != null ? <span className="ho-badge">{String(props.count)}</span> : null}
    </span>
  )
}

function IconNumberText({ props }) {
  if (!visible(props)) return null
  return (
    <span className="ho-icon-number-text" style={css(props)} data-ho="IconNumberText">
      <Icon props={props} />
      <span>{text(props, 'number')}</span>
      <span>{text(props)}</span>
    </span>
  )
}

function IconNumberButton({ props }) {
  if (!visible(props)) return null
  return (
    <button
      type="button"
      className="ho-icon-number-button"
      style={css(props)}
      data-ho="IconNumberButton"
      disabled={props?.disable === true}
    >
      <Icon props={props} />
      <span>{text(props, 'number')}</span>
    </button>
  )
}

function IconButton({ props, onAction }) {
  if (!visible(props)) return null
  return (
    <Button
      variant="ghost"
      size={props?.size}
      disabled={props?.disable === true}
      style={css(props)}
      onClick={onAction ? () => onAction('IconButton', props) : undefined}
    >
      <Icon props={props} />
      {text(props) ? <span>{text(props)}</span> : null}
    </Button>
  )
}

function Video({ props }) {
  if (!visible(props)) return null
  return (
    <video
      className="ho-video"
      src={props?.video_url}
      poster={props?.poster_url}
      controls
      autoPlay={props?.autoplay === true}
      muted={props?.muted === true}
      width={props?.width}
      height={props?.height}
      style={css(props)}
      data-ho="Video"
    />
  )
}

function StarRating({ props }) {
  if (!visible(props)) return null
  const rating = Math.max(0, Math.min(5, Math.round(Number(props?.rating) || 0)))

  return (
    <span
      className="ho-stars"
      aria-label={`${rating} out of 5`}
      style={css(props)}
      data-ho="StarRating"
    >
      {'★'.repeat(rating)}
      {'☆'.repeat(5 - rating)}
    </span>
  )
}

function InputSwitch({ props, onAction }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-switch-${props.name}` : undefined

  return (
    <label className="ho-switch" htmlFor={id} style={css(props)} data-ho="InputSwitch">
      <input
        id={id}
        name={props?.name}
        type="checkbox"
        role="switch"
        defaultChecked={props?.value === true}
        onChange={(event) => emitValue(onAction, 'InputSwitch', props, event.target.checked)}
      />
      <span>{text(props)}</span>
    </label>
  )
}

function MultiSelect({ props, onAction }) {
  if (!visible(props)) return null
  const values = Array.isArray(props?.values) ? props.values : []
  const options = (Array.isArray(props?.options) ? props.options : []).map((option) =>
    typeof option === 'object' && option !== null ? option : { value: option, label: String(option) },
  )
  const id = props?.name ? `ho-multi-${props.name}` : undefined

  return (
    <Field label={text(props, 'label')} htmlFor={id} style={css(props)}>
      <div id={id} className="ho-multi" data-ho="MultiSelect">
        {options.map((option, index) => (
          <label key={String(option.value ?? index)}>
            <input
              type="checkbox"
              name={props?.name}
              value={option.value ?? ''}
              defaultChecked={values.includes(option.value)}
              onChange={(event) => {
                const current = new Set(values)
                if (event.target.checked) current.add(option.value)
                else current.delete(option.value)
                emitValue(onAction, 'MultiSelect', props, [...current])
              }}
            />
            <span>{option.label ?? String(option.value ?? '')}</span>
          </label>
        ))}
      </div>
    </Field>
  )
}

function Calendar({ props, onAction }) {
  if (!visible(props)) return null
  const id = props?.name ? `ho-calendar-${props.name}` : undefined

  return (
    <Field label={text(props, 'label')} htmlFor={id} style={css(props)}>
      <input
        id={id}
        name={props?.name}
        type="date"
        className="ho-input"
        defaultValue={props?.value ?? props?.default ?? ''}
        data-ho="Calendar"
        onChange={(event) => emitValue(onAction, 'Calendar', props, event.target.value)}
      />
    </Field>
  )
}

function Qrcode({ props }) {
  if (!visible(props)) return null
  const value = text(props, 'code') ?? text(props) ?? ''
  const qr = useMemo(() => {
    if (!value) return null
    try {
      return QRCode.create(value, { errorCorrectionLevel: props?.level ?? props?.error_correction ?? 'M' })
    } catch {
      return null
    }
  }, [value, props?.level, props?.error_correction])

  if (!qr) {
    return (
      <div className="ho-qrcode" style={css(props)} data-ho="Qrcode" data-code={value}>
        {value}
      </div>
    )
  }

  const size = qr.modules.size
  let path = ''
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      if (qr.modules.get(x, y)) path += `M${x},${y}h1v1h-1z`
    }
  }

  return (
    <div className="ho-qrcode" style={css(props)} data-ho="Qrcode" data-code={value}>
      <svg
        viewBox={`0 0 ${size} ${size}`}
        role="img"
        aria-label={text(props, 'label') ?? value}
        shapeRendering="crispEdges"
      >
        <rect width={size} height={size} fill="var(--ho-surface, #fff)" />
        <path d={path} fill="var(--ho-ink, #000)" />
      </svg>
    </div>
  )
}

function Hero({ props, children }) {
  if (!visible(props)) return null
  return (
    <section className="ho-hero" style={css(props)} data-ho="Hero">
      {text(props, 'title') ? <h1>{text(props, 'title')}</h1> : null}
      {text(props) ? <p>{text(props)}</p> : null}
      {props?.image_src ? <img src={props.image_src} alt="" /> : null}
      {children}
    </section>
  )
}

function Logo({ props }) {
  if (!visible(props)) return null
  return (
    <span className="ho-logo" style={css(props)} data-ho="Logo">
      {props?.image_src ? <img src={props.image_src} alt={text(props) ?? 'logo'} /> : null}
      {text(props) ? <span>{text(props)}</span> : null}
    </span>
  )
}

function Clock({ props }) {
  if (!visible(props)) return null
  const supplied = props?.time ?? props?.now ?? text(props)
  let display = supplied == null ? '' : String(supplied)
  if (supplied == null) {
    display = new Intl.DateTimeFormat(props?.locale ?? undefined, {
      hour: '2-digit',
      minute: '2-digit',
      timeZone: props?.timezone ?? props?.time_zone ?? undefined,
    }).format(new Date())
  }
  return (
    <time
      className="ho-clock"
      style={css(props)}
      data-ho="Clock"
      dateTime={supplied == null ? undefined : String(supplied)}
      data-timezone={props?.timezone ?? props?.time_zone ?? undefined}
    >
      {display}
    </time>
  )
}

function ElementOption({ props, children }) {
  if (!visible(props)) return null
  return (
    <span className="ho-option" style={css(props)} data-ho="ElementOption">
      {children ?? text(props)}
    </span>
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
  Header,
  Footer,
  Navbar,
  SideBar,
  Toolbar,
  ActionBar,
  CardSwiper,
  NavMenu,
  PopupMenu,
  AnnotationText,
  Icon,
  IconNumber,
  IconTitle,
  IconNumberText,
  IconNumberButton,
  IconButton,
  Video,
  StarRating,
  InputSwitch,
  MultiSelect,
  Calendar,
  Qrcode,
  Hero,
  Logo,
  Clock,
  ElementOption,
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
