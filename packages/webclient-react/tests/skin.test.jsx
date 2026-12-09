import { renderToStaticMarkup } from 'react-dom/server'

import { describe, expect, it } from 'vitest'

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
} from '../src/skin/index.jsx'

/**
 * The skins are pure: no state, no data, no i18n. So the assertions here are
 * about markup and class names only — the pixels are the theme pack's business,
 * and are checked by building the app and looking at it.
 */
const html = (element) => renderToStaticMarkup(element)

describe('Panel', () => {
  it('renders a title and actions in the header, children in the body', () => {
    const markup = html(
      <Panel title="Open work" actions={<span>12</span>}>
        <p>body</p>
      </Panel>,
    )

    expect(markup).toContain('ho-panel')
    expect(markup).toContain('ho-panel__title')
    expect(markup).toContain('Open work')
    expect(markup).toContain('ho-panel__actions')
    expect(markup).toContain('ho-panel__body')
    expect(markup).toContain('<p>body</p>')
  })

  it('omits the header when there is nothing to put in it', () => {
    expect(html(<Panel>body</Panel>)).not.toContain('ho-panel__head')
  })

  it('only notches when asked', () => {
    expect(html(<Panel>body</Panel>)).not.toContain('ho-panel--notch')
    expect(html(<Panel notch>body</Panel>)).toContain('ho-panel--notch')
  })
})

describe('Button', () => {
  it('defaults to the quiet variant and carries size, props and type', () => {
    const markup = html(<Button disabled>Run</Button>)

    expect(markup).toContain('ho-btn--ghost')
    expect(markup).not.toContain('ho-btn--sm')
    expect(markup).toContain('disabled')
    expect(markup).toContain('type="button"')
  })

  it('takes a variant and a size', () => {
    const markup = html(
      <Button variant="primary" size="sm">
        Run
      </Button>,
    )

    expect(markup).toContain('ho-btn--primary')
    expect(markup).toContain('ho-btn--sm')
  })
})

describe('Badge', () => {
  it('maps a tone to its class and its terminal glyph', () => {
    expect(html(<Badge tone="active">OK</Badge>)).toContain('ho-badge--active')
    expect(html(<Badge tone="critical">FAIL</Badge>)).toContain('ho-badge--critical')
    expect(html(<Badge tone="critical">FAIL</Badge>)).toContain('✕')
    // Only the scanning state blinks: it is the one that means "in progress".
    expect(html(<Badge tone="scanning">…</Badge>)).toContain('ho-badge__glyph--blink')
    expect(html(<Badge tone="active">OK</Badge>)).not.toContain('ho-badge__glyph--blink')
  })

  it('falls back to the active tone for an unknown one', () => {
    expect(html(<Badge tone="nope">?</Badge>)).toContain('ho-badge--active')
  })
})

describe('Progress', () => {
  it('clamps the value and exposes it to assistive tech', () => {
    const markup = html(<Progress value={140} label="Loading" />)

    expect(markup).toContain('aria-valuenow="100"')
    expect(markup).toContain('aria-valuemin="0"')
    expect(markup).toContain('aria-valuemax="100"')
    expect(markup).toContain('100%')
  })

  it('draws the ASCII bar with both brackets, 20 cells wide', () => {
    const markup = html(<Progress value={50} showValue={false} />)
    const bar = /=+ */.exec(markup.replace(/<[^>]+>/g, ''))

    expect(bar).not.toBeNull()
    expect(bar[0]).toHaveLength(20)
    expect(bar[0].trim()).toHaveLength(10)
    expect(markup).toContain('ho-progress__bracket')
  })
})

describe('Separator', () => {
  it('is a plain rule without a label', () => {
    const markup = html(<Separator />)

    expect(markup).toContain('role="separator"')
    expect(markup).toContain('ho-sep__line')
    expect(markup).not.toContain('ho-sep__label')
  })

  it('carries the label and can be vertical', () => {
    expect(html(<Separator label="Locale" />)).toContain('Locale')
    expect(html(<Separator vertical />)).toContain('aria-orientation="vertical"')
  })
})

describe('StatusText', () => {
  it('renders a label, a value and the tone that colours it', () => {
    const markup = html(
      <StatusText label="endpoint" tone="critical">
        http://localhost:8080
      </StatusText>,
    )

    expect(markup).toContain('ho-status--critical')
    expect(markup).toContain('ho-status__label')
    expect(markup).toContain('ho-status__value')
    expect(markup).toContain('http://localhost:8080')
  })
})

describe('form controls', () => {
  it('links the label to the control', () => {
    const markup = html(
      <Field label="endpoint" htmlFor="endpoint-input" hint="http(s) only">
        <Input id="endpoint-input" placeholder="http://localhost:8080" />
      </Field>,
    )

    expect(markup).toContain('for="endpoint-input"')
    expect(markup).toContain('id="endpoint-input"')
    expect(markup).toContain('ho-field__hint')
    expect(markup).toContain('ho-input')
  })

  it('styles a native select rather than reimplementing one', () => {
    const markup = html(
      <Select defaultValue="zh">
        <option value="zh">zh</option>
      </Select>,
    )

    expect(markup).toContain('<select')
    expect(markup).toContain('ho-select')
    expect(markup).toContain('selected')
  })
})

describe('new objects', () => {
  it('renders tabs, marking the current one and reporting clicks', () => {
    const markup = html(
      <Tabs
        tabs={[
          { text: 'Inbox', active: true, count: 3 },
          { text: 'Done', href: '/done' },
        ]}
      />,
    )

    expect(markup).toContain('ho-tabs__tab--active')
    expect(markup).toContain('aria-current="page"')
    expect(markup).toContain('href="/done"')
    expect(markup).toContain('ho-tabs__count')
  })

  it('renders a menu as a disclosure, with link and button items', () => {
    const markup = html(
      <Menu label="actions">
        <MenuItem text="Open" href="/open" />
        <MenuItem text="Delete" />
      </Menu>,
    )

    expect(markup).toContain('<details')
    expect(markup).toContain('ho-menu__summary')
    expect(markup).toContain('href="/open"')
    expect(markup).toContain('<button')
  })

  it('draws a line chart from points, and a bar chart from the same shape', () => {
    const line = html(<Chart series={[{ name: 'load', points: [1, 4, 2] }]} />)
    expect(line).toContain('<polyline')
    expect(line).toContain('ho-chart__legend')

    const bar = html(<Chart type="bar" series={[{ points: [1, 4, 2] }]} />)
    expect(bar).toContain('<rect')
    expect(bar).not.toContain('<polyline')
  })

  it('renders a static table, with or without its header', () => {
    const markup = html(
      <TableView columns={[{ field: 'title', label: 'Title' }]} rows={[{ title: 'first' }]} />,
    )
    expect(markup).toContain('<th>Title</th>')
    expect(markup).toContain('<td>first</td>')

    const noHeader = html(
      <TableView columns={['title']} rows={[{ title: 'first' }]} showHeader={false} />,
    )
    expect(noHeader).not.toContain('<thead>')
  })
})
