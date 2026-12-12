import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { describe, expect, it, vi } from 'vitest'

import { el } from '@highorder/webclient-core'

import { HighOrderApp } from '../src/HighOrderApp.jsx'

globalThis.IS_REACT_ACT_ENVIRONMENT = true

function mount(node) {
  const host = document.createElement('div')
  document.body.append(host)
  const root = createRoot(host)
  return {
    host,
    render: (ui) => act(() => root.render(ui)),
    unmount: () => {
      act(() => root.unmount())
      host.remove()
    },
  }
}

describe('HighOrderApp page actions', () => {
  it('posts a named click with current form values and applies the new page', async () => {
    const tree = el('Page', {}, [
      el('Input', { name: 'email', value: 'ada@example.test' }),
      el('Button', { name: 'save', text: 'Save', meta: { id: 7 } }),
    ])
    const next = { ...page, revision: 2, tree, effects: [] }
    const pageClient = {
      current: page,
      event: vi.fn(async () => next),
      load: vi.fn(),
    }
    const onPage = vi.fn()
    const onEvent = vi.fn()
    const mounted = mount(null)

    mounted.render(
      <HighOrderApp
        page={{ ...page, tree }}
        pageClient={pageClient}
        onPage={onPage}
        onEvent={onEvent}
      />,
    )
    await act(async () => {
      mounted.host.querySelector('button').dispatchEvent(new MouseEvent('click', { bubbles: true }))
      await Promise.resolve()
    })

    expect(pageClient.event).toHaveBeenCalledWith({
      name: 'save',
      event: 'click',
      values: { email: 'ada@example.test' },
      meta: { id: 7 },
    })
    expect(onPage).toHaveBeenCalledWith(next)
    expect(onEvent).not.toHaveBeenCalledWith('error', expect.anything())

    mounted.unmount()
  })

  it('keeps the plain onAction path when no page client is supplied', () => {
    const onAction = vi.fn()
    const tree = el('Button', { text: 'Run' })
    const mounted = mount(null)
    mounted.render(<HighOrderApp tree={tree} onAction={onAction} />)

    act(() => {
      mounted.host.querySelector('button').dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })

    expect(onAction).toHaveBeenCalledWith('Button', expect.objectContaining({ text: 'Run' }))
    mounted.unmount()
  })
})

const page = { page: 'cart', url: '/cart', revision: 1, tree: el('Page', {}), effects: [] }
