/**
 * The embedding path, end to end: the custom element, the React renderer, a
 * theme pack, and a page described as a plain tree.
 *
 * Nothing here is React-specific except `createElementRenderer` — the element
 * itself stays framework-free, and the tree is JSON.
 */

import { el } from '@highorder/webclient-core'
import { defineElement, RENDER_SLOT } from '@highorder/webclient-element'

// The pack's stylesheet stays on the document: its per-theme blocks also match
// `highorder-app[theme="…"]`, and custom properties inherit into a shadow root
// from the host element — no injection needed for the colours.
import '@highorder/webclient-theme-shenkong/theme.css'

import { createElementRenderer } from './index.js'

defineElement()

const PAGE = el('Page', {}, [
  el('Title', { title: 'Embedded', sub_title: 'the element path', level: 2 }),
  el('PlainText', { text: '这块界面来自一条 JSON 树，通过自定义元素渲染。' }),
  el('Divider', { label: 'state' }),
  el('Row', {}, [
    el('StatusText', { label: 'link', text: 'online' }),
    el('StatusText', { label: 'queue', text: '0 jobs' }),
  ]),
  el('Progressbar', { label: 'build', percent: 64 }),
  el('Row', {}, [
    el('Tag', { text: 'ACTIVE', color: 'green' }),
    el('Button', { text: 'RUN', style: { tags: ['primary'] } }),
  ]),
])

for (const id of ['one', 'two']) {
  const element = document.getElementById(id)
  // The renderer is the only place React enters.
  element[RENDER_SLOT] = createElementRenderer()
  element.tree = PAGE
}
