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
