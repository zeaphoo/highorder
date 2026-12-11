import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { renderToStaticMarkup } from 'react-dom/server'

import { describe, expect, it } from 'vitest'

import { el, tx } from '@highorder/webclient-core'

import { RenderTree } from '../src/render/RenderTree.jsx'
import { createComponentSet, defaultComponents } from '../src/render/components.jsx'
import { styleToCss } from '../src/render/style.js'

/**
 * The render layer is the other half of the core's protocol: the core says what
 * a tree is, this says what it looks like. The assertions below are about
 * mapping — which Hola object became which component, and which prop landed
 * where — not about pixels.
 */
const html = (tree, options) => renderToStaticMarkup(<RenderTree node={tree} {...options} />)

globalThis.IS_REACT_ACT_ENVIRONMENT = true

describe('RenderTree', () => {
  it('renders text nodes as text', () => {
    expect(html(tx('hello'))).toBe('hello')
  })

  it('renders nothing for an empty tree', () => {
    expect(html(null)).toBe('')
  })

  it('maps a Card onto a panel with its title, subtitle and body', () => {
    const markup = html(
      el('Card', { title: 'Open work', sub_title: 'last 24h', text: 'three items' }, [el('PlainText', { text: 'hi' })]),
    )

    expect(markup).toContain('ho-panel')
    expect(markup).toContain('Open work')
    expect(markup).toContain('last 24h')
    expect(markup).toContain('three items')
    expect(markup).toContain('hi')
  })

  it('honours visible: false by dropping the object and its subtree', () => {
    const markup = html(el('Column', {}, [el('PlainText', { text: 'a', visible: false }), el('PlainText', { text: 'b' })]))

    expect(markup).not.toContain('>a<')
    expect(markup).toContain('>b<')
  })

  it('keeps an unsupported object and its children, and names the type', () => {
    const markup = html(el('MapCanvas', { zoom: 3 }, [tx('child')]))

    expect(markup).toContain('data-ho-unknown="MapCanvas"')
    expect(markup).toContain('child')
  })
})

describe('objects', () => {
  it('picks a heading level for Title', () => {
    expect(html(el('Title', { title: 'T', level: 2 }))).toContain('<h2')
    // An absurd level is clamped rather than producing <h99>.
    expect(html(el('Title', { title: 'T', level: 99 }))).toContain('<h6')
  })

  it('turns Button style tags into variants, and href into a link', () => {
    expect(html(el('Button', { text: 'Run', style: { tags: ['primary'] } }))).toContain('ho-btn--primary')
    expect(html(el('Button', { text: 'Stop', style: { tags: ['danger'] } }))).toContain('ho-btn--danger')

    const link = html(el('Button', { text: 'Docs', href: '/docs', open_new: true }))
    expect(link).toContain('<a')
    expect(link).toContain('href="/docs"')
    expect(link).toContain('target="_blank"')
  })

  it('reports the action instead of pretending to do something', () => {
    const seen = []
    const host = document.createElement('div')
    document.body.append(host)
    const root = createRoot(host)

    act(() =>
      root.render(
        <RenderTree
          node={el('Button', { text: 'Run' })}
          onAction={(type, props) => seen.push([type, props.text])}
        />,
      ),
    )
    act(() => {
      host.querySelector('button').dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })

    expect(seen).toEqual([['Button', 'Run']])

    act(() => root.unmount())
    host.remove()
  })

  it('reads Progressbar from percent, or from value and total', () => {
    expect(html(el('Progressbar', { percent: 25 }))).toContain('aria-valuenow="25"')
    expect(html(el('Progressbar', { value: 1, total: 4 }))).toContain('aria-valuenow="25"')
  })

  it('maps Tag colour words onto badge tones', () => {
    expect(html(el('Tag', { text: 'OK', color: 'green' }))).toContain('ho-badge--active')
    expect(html(el('Tag', { text: 'BAD', color: 'red' }))).toContain('ho-badge--critical')
    expect(html(el('Tag', { text: '?' }))).toContain('ho-badge--active')
  })

  it('renders a Dropdown from TextOption children or from an options array', () => {
    const fromChildren = html(el('Dropdown', { name: 'loc', label: 'locale' }, [el('TextOption', { value: 'zh', label: 'zh' })]))
    expect(fromChildren).toContain('<select')
    expect(fromChildren).toContain('locale')
    expect(fromChildren).toContain('<option value="zh">zh</option>')

    const fromProps = html(el('Dropdown', { options: [{ value: 'en', label: 'EN' }] }))
    expect(fromProps).toContain('<option value="en">EN</option>')
  })

  it('renders a DataTable with its columns, and is honest when there are no rows', () => {
    const markup = html(
      el('DataTable', {}, [el('TableColumn', { field: 'title', label: 'Title' }), el('TableColumn', { field: 'owner' })]),
    )

    expect(markup).toContain('<th>Title</th>')
    expect(markup).toContain('<th>owner</th>')
    expect(markup).toContain('no rows')
  })

  it('renders rows when the host already resolved the query', () => {
    const markup = html(
      el('DataTable', { rows: [{ title: 'first' }] }, [el('TableColumn', { field: 'title', label: 'Title' })]),
    )

    expect(markup).toContain('<td>first</td>')
    expect(markup).not.toContain('no rows')
  })
})

describe('interaction and fidelity', () => {
  function mount(node, onAction) {
    const host = document.createElement('div')
    document.body.append(host)
    const root = createRoot(host)
    act(() => root.render(<RenderTree node={node} onAction={onAction} />))
    return { host, root }
  }

  const cleanup = ({ host, root }) => {
    act(() => root.unmount())
    host.remove()
  }

  it('draws a real QR matrix, not just the payload text', () => {
    const markup = html(el('Qrcode', { code: 'https://example.test/order/42', label: 'order' }))
    expect(markup).toContain('<svg')
    expect(markup).toContain('<path')
    expect(markup).toContain('data-code="https://example.test/order/42"')
  })

  it('injects the clock value and timezone instead of reading the wall clock', () => {
    const markup = html(el('Clock', { time: '09:41', timezone: 'Asia/Tokyo' }))
    expect(markup).toContain('09:41')
    expect(markup).toContain('data-timezone="Asia/Tokyo"')
  })

  it('sorts a DataTable by a sortable column', () => {
    const { host, root } = mount(
      el('DataTable', { rows: [{ title: 'b' }, { title: 'a' }] }, [
        el('TableColumn', { field: 'title', label: 'Title', sortable: true }),
      ]),
    )

    const before = [...host.querySelectorAll('tbody td')].map((cell) => cell.textContent)
    expect(before).toEqual(['b', 'a'])

    act(() => host.querySelector('.ho-table__sort').dispatchEvent(new MouseEvent('click', { bubbles: true })))
    const after = [...host.querySelectorAll('tbody td')].map((cell) => cell.textContent)
    expect(after).toEqual(['a', 'b'])
    expect(host.querySelector('th').getAttribute('aria-sort')).toBe('ascending')

    cleanup({ host, root })
  })

  it('pages and selects rows, reporting both through onAction', () => {
    const seen = []
    const { host, root } = mount(
      el(
        'DataTable',
        { page_size: 2, selectable: true, rows: [{ id: 1, title: 'a' }, { id: 2, title: 'b' }, { id: 3, title: 'c' }] },
        [el('TableColumn', { field: 'title', label: 'Title' })],
      ),
      (type, props) => seen.push([type, props]),
    )

    expect(host.querySelectorAll('tbody tr')).toHaveLength(2)
    act(() => host.querySelector('.ho-table__pages button:last-child').dispatchEvent(new MouseEvent('click', { bubbles: true })))
    expect(host.querySelectorAll('tbody tr')).toHaveLength(1)
    expect(host.textContent).toContain('c')

    const checkbox = host.querySelector('tbody input[type="checkbox"]')
    act(() => checkbox.dispatchEvent(new MouseEvent('click', { bubbles: true })))
    expect(host.querySelector('tbody tr').dataset.selected).toBe('true')
    expect(seen.some(([type]) => type === 'DataTable')).toBe(true)

    cleanup({ host, root })
  })

  it('reports form values with their field name', () => {
    const seen = []
    const { host, root } = mount(
      el('Column', {}, [
        el('Input', { name: 'email', label: 'Email' }),
        el('Checkbox', { name: 'agree', text: 'Agree' }),
      ]),
      (type, props) => seen.push([type, props.name, props.value]),
    )

    const input = host.querySelector('input[type="text"]')
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set
    act(() => {
      setter.call(input, 'ada@example.test')
      input.dispatchEvent(new Event('input', { bubbles: true }))
    })
    act(() => host.querySelector('input[type="checkbox"]').dispatchEvent(new MouseEvent('click', { bubbles: true })))

    expect(seen).toContainEqual(['Input', 'email', 'ada@example.test'])
    expect(seen).toContainEqual(['Checkbox', 'agree', true])

    cleanup({ host, root })
  })

  it('gives the mobile containers a real toggle and a swipe track', () => {
    const { host, root } = mount(
      el('Navbar', { title: 'Shop' }, [el('Link', { text: 'Home', target_url: '/' })]),
    )
    expect(host.querySelector('.ho-navbar__toggle')).not.toBeNull()
    act(() => host.querySelector('.ho-navbar__toggle').dispatchEvent(new MouseEvent('click', { bubbles: true })))
    expect(host.querySelector('.ho-navbar').dataset.open).toBe('true')
    cleanup({ host, root })

    const markup = html(el('CardSwiper', {}, [el('Card', { title: 'One' })]))
    expect(markup).toContain('ho-swiper__track')
    expect(markup).toContain('aria-label="next"')
  })
})

describe('component set', () => {
  it('replaces one object without touching the rest', () => {
    const set = createComponentSet({ Card: ({ props }) => <b>custom {props.title}</b> })

    expect(html(el('Card', { title: 'X' }), { components: set })).toContain('<b>custom X</b>')
    expect(html(el('PlainText', { text: 'kept' }), { components: set })).toContain('kept')
  })

  it('drops an object from the set, which makes it fall through to Unknown', () => {
    const set = createComponentSet({ Tag: undefined })

    expect(html(el('Tag', { text: 'x' }), { components: set })).toContain('data-ho-unknown="Tag"')
  })
})

describe('styleToCss', () => {
  it('maps the documented keys and leaves the rest alone', () => {
    const css = styleToCss({ padding: 8, width: '50%', justify: 'center', align: 'center', size_hint: 2, tags: ['x'] })

    expect(css).toEqual({ padding: '8px', width: '50%', justifyContent: 'center', alignItems: 'center', flexGrow: 2 })
  })

  it('returns undefined rather than an empty object', () => {
    expect(styleToCss(undefined)).toBeUndefined()
    expect(styleToCss({ tags: ['full'] })).toBeUndefined()
  })
})

describe('the newer objects', () => {
  it('maps TableView, TabBar, Menu and Chart onto their skins', () => {
    const markup = html(
      el('Page', {}, [
        el('TableView', {
          columns: [{ field: 'title', label: 'Title' }],
          rows: [{ title: 'first' }],
        }),
        el('TabBar', { tabs: [{ text: 'Inbox', checked: true }, { text: 'Done', href: '/done' }] }),
        el('Menu', { label: 'actions' }, [
          el('MenuItem', { text: 'Open', open_url: '/open' }),
          el('MenuItem', { text: 'Delete', disable: true }),
        ]),
        el('Chart', { type: 'bar', labels: ['a', 'b'], series: [{ name: 'load', points: [1, 2] }] }),
      ]),
    )

    expect(markup).toContain('<th>Title</th>')
    expect(markup).toContain('ho-tabs__tab--active')
    expect(markup).toContain('ho-menu__summary')
    expect(markup).toContain('href="/open"')
    expect(markup).toContain('<rect')
  })
})
