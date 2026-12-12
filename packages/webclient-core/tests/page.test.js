import { describe, expect, it, vi } from 'vitest'

import { applyEffects, createPageClient, formValues } from '../src/page.js'
import { el } from '../src/render.js'

function response(body, { status = 200 } = {}) {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  }
}

const tree = el('Page', { name: 'cart' }, [
  el('Input', { name: 'email', value: 'a@b.test' }),
  el('Checkbox', { name: 'agree', value: true }),
  el('MultiSelect', { name: 'tags', values: ['x'] }),
  el('PlainText', { text: 'hello' }),
])

describe('Page transport', () => {
  it('loads a page with Accept: application/json and keeps its response', async () => {
    const fetchImpl = vi.fn(async () =>
      response({ page: 'cart', url: '/cart', revision: 1, tree, effects: [] }),
    )
    const client = createPageClient({ endpoint: '/shop', fetchImpl })

    const page = await client.load('/cart')
    expect(fetchImpl).toHaveBeenCalledWith(
      '/shop/cart',
      expect.objectContaining({ method: 'GET', credentials: 'same-origin' }),
    )
    expect(fetchImpl.mock.calls[0][1].headers.accept).toBe('application/json')
    expect(page.page).toBe('cart')
    expect(client.current).toBe(page)
  })

  it('posts an event with values and updates the current page', async () => {
    const fetchImpl = vi
      .fn()
      .mockResolvedValueOnce(response({ page: 'cart', url: '/cart', revision: 1, tree, effects: [] }))
      .mockResolvedValueOnce(
        response({ page: 'cart', url: '/cart', revision: 2, tree, effects: [{ op: 'refresh' }] }),
      )
    const client = createPageClient({ fetchImpl })

    await client.load('/cart')
    const next = await client.event({
      name: 'cart',
      event: 'submit',
      values: { email: 'new@example.test' },
      meta: { id: 2 },
    })

    const [url, options] = fetchImpl.mock.calls[1]
    expect(url).toBe('/cart')
    expect(options.method).toBe('POST')
    expect(JSON.parse(options.body)).toEqual({
      name: 'cart',
      event: 'submit',
      values: { email: 'new@example.test' },
      meta: { id: 2 },
    })
    expect(next.revision).toBe(2)
    expect(client.current.revision).toBe(2)
  })

  it('rejects an event before load and a non-page response', async () => {
    const client = createPageClient({ fetchImpl: vi.fn() })
    await expect(client.event({ event: 'click' })).rejects.toMatchObject({
      code: 'page_not_loaded',
    })

    const bad = createPageClient({
      fetchImpl: vi.fn(async () => response({ hello: true })),
    })
    await expect(bad.load('/')).rejects.toMatchObject({ code: 'protocol_mismatch' })
  })
})

describe('page helpers', () => {
  it('collects named form values from the tree', () => {
    expect(formValues(tree)).toEqual({
      email: 'a@b.test',
      agree: true,
      tags: ['x'],
    })
  })

  it('runs every effect through the matching handler', async () => {
    const seen = []
    const handled = await applyEffects(
      {
        effects: [
          { op: 'navigate', route: '/done' },
          { op: 'refresh', args: { page: 2 } },
          { op: 'alert', text: 'saved' },
          { op: 'open_modal', name: 'confirm', tree },
          { op: 'close_modal', name: 'confirm' },
          { op: 'unknown', value: 1 },
        ],
      },
      {
        navigate: (route) => seen.push(['navigate', route]),
        refresh: (args) => seen.push(['refresh', args]),
        alert: (effect) => seen.push(['alert', effect.text]),
        openModal: (name) => seen.push(['open', name]),
        closeModal: (name) => seen.push(['close', name]),
      },
    )

    expect(seen).toEqual([
      ['navigate', '/done'],
      ['refresh', { page: 2 }],
      ['alert', 'saved'],
      ['open', 'confirm'],
      ['close', 'confirm'],
    ])
    expect(handled.map((item) => item.op)).toEqual([
      'navigate',
      'refresh',
      'alert',
      'open_modal',
      'close_modal',
      'unknown',
    ])
  })
})

describe('default action loop', () => {
  it('maps controls to change and buttons to click', async () => {
    const { eventForAction } = await import('../src/page.js')
    expect(eventForAction('Input')).toBe('change')
    expect(eventForAction('Checkbox')).toBe('change')
    expect(eventForAction('Button')).toBe('click')
    expect(eventForAction('DataTable.sort')).toBe('sort')
    expect(eventForAction('DataTable')).toBe('select')
  })

  it('dispatches name, mapped event, form values and meta', async () => {
    const fetchImpl = vi
      .fn()
      .mockResolvedValueOnce(response({ page: 'cart', url: '/cart', revision: 1, tree, effects: [] }))
      .mockResolvedValueOnce(
        response({
          page: 'cart',
          url: '/cart',
          revision: 2,
          tree,
          effects: [{ op: 'alert', text: 'saved' }],
        }),
      )
    const client = createPageClient({ fetchImpl })
    const { createPageController } = await import('../src/page.js')
    const seen = []
    const controller = createPageController({ client, onChange: (page) => seen.push(page.revision) })

    await client.load('/cart')
    controller.update(client.current)
    const result = await controller.dispatch({
      type: 'Input',
      props: { name: 'email', meta: { id: 7 } },
    })

    expect(result.page.revision).toBe(2)
    expect(seen).toEqual([1, 2])
    expect(JSON.parse(fetchImpl.mock.calls[1][1].body)).toEqual({
      name: 'email',
      event: 'change',
      values: { email: 'a@b.test', agree: true, tags: ['x'] },
      meta: { id: 7 },
    })
    expect(result.effects).toEqual([{ op: 'alert', text: 'saved' }])
  })

  it('skips an action without a name instead of posting', async () => {
    const client = createPageClient({ fetchImpl: vi.fn() })
    const { createPageController } = await import('../src/page.js')
    const controller = createPageController({ client, page: { page: 'p', url: '/', revision: 1, tree, effects: [] } })
    const result = await controller.dispatch({ type: 'Button', props: {} })
    expect(result.skipped).toBe('no_name')
  })
})
