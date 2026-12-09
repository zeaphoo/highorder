import { useEffect, useRef, useState } from 'react'

import { el } from '@highorder/webclient-core'
import { RENDER_SLOT, defineElement } from '@highorder/webclient-element'
import { createElementRenderer } from '@highorder/webclient-react'
import {
  THEMES,
  DEFAULT_THEME,
  designForTheme,
  isThemeId,
} from '@highorder/webclient-theme-shenkong'

defineElement()

/**
 * The app.
 *
 * It is the only product: there is no second client, and no React component API.
 * What you see below is a host page — pickers, frames, a footer — and two
 * `<highorder-app>` elements. The client inside them gets its styles by
 * injection and its theme by inheritance; the app's own chrome reads the same
 * theme variables.
 *
 * One element draws the client's own shell (the connection state machine), the
 * other draws a page described as a tree — which is what a real page will be.
 */
export default function App() {
  const [locale, setLocale] = useState('zh')
  const [endpoint, setEndpoint] = useState('')
  // `?theme=amber` deep-links a theme: handy for screenshots and for checking a
  // theme without touching the picker.
  const [theme, setTheme] = useState(() => {
    const wanted = new URLSearchParams(window.location.search).get('theme')
    return isThemeId(wanted) ? wanted : DEFAULT_THEME
  })

  const design = designForTheme(theme)
  const options = { theme, design, locale, endpoint }

  return (
    // `ho-app` is the pack's token scope: the generated blocks match
    // `.ho-app[data-theme]`, so the app's own chrome opts into the same
    // variables the client uses (its base styles still come from app.css).
    <div className="ho-app app-shell" data-theme={theme} data-design={design}>
      <main className="page">
        <header className="page__header">
          <h1>HighOrder</h1>
          <p>前后端一体的编程语言 — one app, one element, ten themes</p>
        </header>

        <section className="page__controls">
          <label>
            endpoint
            <input
              value={endpoint}
              placeholder="http://localhost:8080"
              onChange={(event) => setEndpoint(event.target.value)}
            />
          </label>
          <label>
            locale
            <select value={locale} onChange={(event) => setLocale(event.target.value)}>
              <option value="zh">zh</option>
              <option value="en">en</option>
            </select>
          </label>
          <label>
            theme
            <select value={theme} onChange={(event) => setTheme(event.target.value)}>
              {THEMES.map(({ id, label }) => (
                <option key={id} value={id}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <ThemeSwatches />
          <span className="page__design" title="the design language this theme implies">
            {design}
          </span>
        </section>

        <section className="page__frame">
          <p className="page__label">client shell · no tree</p>
          <ClientElement options={options} />
        </section>

        <section className="page__frame">
          <p className="page__label">a page · a render-protocol tree</p>
          <ClientElement options={options} tree={DEMO_PAGE} />
        </section>

        <footer className="page__footer">
          对外只有一个入口：<code>&lt;highorder-app&gt;</code>。React 只是它内部的渲染实现，
          主题包是独立包，样式由渲染器注入 shadow root，颜色靠自定义属性继承。
        </footer>
      </main>
    </div>
  )
}

/**
 * The pack's colour aliases, used as utilities.
 *
 * These are `bg-surface` / `bg-primary` / `text-muted-foreground` — the
 * `@theme inline` block in the pack, compiled by *this* stylesheet. They only
 * exist because the app owns the Tailwind root; a library-shipped Tailwind could
 * never see them (see app.css).
 */
function ThemeSwatches() {
  return (
    <span className="flex items-center gap-1" aria-hidden="true">
      <span className="h-3 w-5 rounded-none border border-border bg-surface-raised" />
      <span className="h-3 w-5 bg-primary" />
      <span className="h-3 w-5 bg-warning" />
      <span className="h-3 w-5 bg-danger" />
      <span className="ml-1 text-[0.6rem] tracking-widest text-muted-foreground uppercase">
        tokens
      </span>
    </span>
  )
}

/**
 * One element, kept in sync with the app's state.
 *
 * The property is the only way to hand over a tree (an attribute would have to be
 * a string), so this is a ref plus an effect rather than JSX attributes — the
 * same three lines every embedder writes.
 */
function ClientElement({ options, tree = null }) {
  const ref = useRef(null)

  useEffect(() => {
    const element = ref.current
    if (!element) {
      return
    }
    if (!element[RENDER_SLOT]) {
      element[RENDER_SLOT] = createElementRenderer()
    }
    element.configure(options)
    element.tree = tree
  }, [options.theme, options.design, options.locale, options.endpoint, tree])

  return <highorder-app ref={ref} />
}

/**
 * A page built the way the server will build it: a plain JSON tree of Hola
 * objects. Nothing here knows it is React — the renderer does the mapping.
 */
const DEMO_PAGE = el('Page', {}, [
  el('Title', { title: 'Open work', sub_title: 'a tree, not JSX', level: 2 }),
  el('PlainText', { text: '同一棵 .hola 树里放着数据、逻辑和界面；客户端只负责把对象画出来。' }),
  el('Divider', { label: 'state' }),
  el('Row', {}, [
    el('StatusText', { label: 'link', text: 'online' }),
    el('StatusText', { label: 'queue', text: '0 jobs' }),
  ]),
  el('Progressbar', { label: 'build', percent: 42 }),
  el('Row', {}, [
    el('Tag', { text: 'ACTIVE', color: 'green' }),
    el('Tag', { text: 'WARN', color: 'amber' }),
    el('Tag', { text: 'DOWN', color: 'red' }),
    el('Button', { text: 'RUN', style: { tags: ['primary'] } }),
    el('Button', { text: 'STOP', style: { tags: ['danger'] } }),
  ]),
  el('Input', { name: 'name', label: 'name', value: 'hola' }),
  el('Dropdown', { name: 'locale', label: 'locale' }, [
    el('TextOption', { value: 'zh', label: 'zh' }),
    el('TextOption', { value: 'en', label: 'en' }),
  ]),
  el('DataTable', { rows: [] }, [
    el('TableColumn', { field: 'title', label: 'Title' }),
    el('TableColumn', { field: 'owner', label: 'Owner' }),
  ]),
])
