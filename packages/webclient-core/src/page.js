/**
 * Page transport: the JSON half of `docs/hola/page.md`.
 *
 * The server owns a Page: `GET route` renders its tree, `POST route` runs one
 * event and returns a new tree plus `effects`. This module is the DOM-free
 * client for that exchange, so the React client and the custom element share
 * one implementation.
 */

import { TransportError } from './protocol.js'
import { walk } from './render.js'

export const PAGE_ACCEPT = 'application/json'

/** Controls whose `name` contributes to a Page event's `values` object. */
const VALUE_TYPES = new Set([
  'Input',
  'Textarea',
  'Dropdown',
  'Checkbox',
  'InputSwitch',
  'MultiSelect',
  'Calendar',
])

export function createPageClient({
  endpoint = '',
  fetchImpl = globalThis.fetch,
  headers = {},
} = {}) {
  if (typeof fetchImpl !== 'function') {
    throw new TypeError('createPageClient: no fetch implementation available')
  }

  let current = null
  const base = endpoint.replace(/\/+$/, '')
  const urlFor = (path) => (path.startsWith('http://') || path.startsWith('https://') ? path : `${base}${path}`)

  async function request(path, options) {
    let response
    try {
      response = await fetchImpl(urlFor(path), options)
    } catch (cause) {
      throw new TransportError(`page request failed: ${path}`, { cause })
    }

    let body = null
    try {
      body = await response.json()
    } catch {
      body = null
    }

    if (!response.ok) {
      throw new TransportError(body?.error?.message || `HTTP ${response.status} for ${path}`, {
        status: response.status,
        code: body?.error?.code || 'page_error',
      })
    }
    if (!body || typeof body !== 'object' || !body.tree) {
      throw new TransportError(`invalid page response for ${path}`, {
        status: response.status,
        code: 'protocol_mismatch',
      })
    }
    return body
  }

  return {
    get current() {
      return current
    },

    /** Load and render one Page URL. */
    async load(path) {
      current = await request(path, {
        method: 'GET',
        headers: { accept: PAGE_ACCEPT, ...headers },
        credentials: 'same-origin',
      })
      return current
    },

    /** Run one event on the currently loaded Page. */
    async event({ name, event, values = {}, meta = {} }) {
      if (!current) {
        throw new TransportError('page is not loaded', { code: 'page_not_loaded' })
      }
      if (typeof event !== 'string' || event === '') {
        throw new TypeError('page.event: event must be a non-empty string')
      }
      current = await request(current.url || '/', {
        method: 'POST',
        headers: { accept: PAGE_ACCEPT, 'content-type': 'application/json', ...headers },
        credentials: 'same-origin',
        body: JSON.stringify({ name, event, values, meta }),
      })
      return current
    },
  }
}

/** Collect the named control values from a render tree. */
export function formValues(tree) {
  const values = {}
  walk(tree, (node) => {
    if (node.kind !== 'element' || !VALUE_TYPES.has(node.type)) return
    const name = node.props?.name
    if (typeof name !== 'string' || name === '') return
    if (node.type === 'Checkbox' || node.type === 'InputSwitch') {
      values[name] = node.props?.value === true
    } else if (node.type === 'MultiSelect') {
      values[name] = Array.isArray(node.props?.values) ? [...node.props.values] : []
    } else {
      values[name] = node.props?.value ?? node.props?.default ?? ''
    }
  })
  return values
}

/** Apply a response's effects through the host's handlers. */
export async function applyEffects(response, handlers = {}) {
  const handled = []
  for (const effect of response?.effects ?? []) {
    const op = effect?.op
    switch (op) {
      case 'navigate':
        handled.push({ op, route: effect.route })
        await handlers.navigate?.(effect.route, effect)
        break
      case 'refresh':
        handled.push({ op, args: effect.args })
        await handlers.refresh?.(effect.args, effect)
        break
      case 'alert':
        handled.push({ op, effect })
        handlers.alert?.(effect)
        break
      case 'open_modal':
        handled.push({ op, name: effect.name, tree: effect.tree })
        handlers.openModal?.(effect.name, effect.tree, effect)
        break
      case 'close_modal':
        handled.push({ op, name: effect.name })
        handlers.closeModal?.(effect.name, effect)
        break
      default:
        handled.push({ op, effect })
    }
  }
  return handled
}
