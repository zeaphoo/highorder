import { createElement } from 'react'
import { createRoot } from 'react-dom/client'

import { HighOrderApp } from './HighOrderApp.jsx'

// The client's whole stylesheet, as a string. Document stylesheets do not cross
// a shadow root, so inside `<highorder-app>` this is what makes the client look
// like itself; the bundler's normal `style.css` import still serves the React
// path, where there is no shadow root to cross.
import CLIENT_STYLES from './style.css?inline'

/**
 * Adapter between the <highorder-app> shell and React.
 *
 * The shell (packages/webclient-element) only knows this contract:
 *
 *   renderer(ctx) -> { update(options), destroy() }
 *   ctx = { host, root, options: { endpoint, locale, theme, design, tree }, emit }
 *
 * Everything React-specific stays on this side of the boundary, so the shell
 * can keep working (and keep being framework-free) without React at all.
 *
 * `styles` is extra CSS text to inject next to the client's own — the theme
 * pack, for an embedder that wants the notches and glows as well as the colours:
 *
 *   import themeCss from '@highorder/webclient-theme-shenkong/theme.css?inline'
 *   el[RENDER_SLOT] = createElementRenderer({ styles: themeCss })
 *
 * `transport` and `storage` are how the host decides where data comes from —
 * the simulator plays recorded answers through the same interface the browser
 * uses for HTTP. They are renderer-level, not attributes: they are objects.
 */
export function createElementRenderer({ styles = [], transport, storage, ...defaults } = {}) {
  return (ctx) => {
    const injected = mountStyles(ctx.root, [CLIENT_STYLES, ...(Array.isArray(styles) ? styles : [styles])])
    const root = createRoot(ctx.root)

    const render = (options = ctx.options) => {
      root.render(
        createElement(HighOrderApp, {
          endpoint: options.endpoint ?? '',
          locale: options.locale ?? 'en',
          theme: options.theme ?? 'light',
          // '' means "not pinned": the theme pack's own default design applies.
          design: options.design || undefined,
          tree: options.tree ?? null,
          transport,
          storage,
          onEvent: (type, detail) => ctx.emit?.(`highorder:${type}`, detail),
          onAction: (type, props) => ctx.emit?.('highorder:action', { type, props }),
          ...defaults,
        }),
      )
    }

    render(ctx.options)

    return {
      update: render,
      destroy: () => {
        root.unmount()
        injected?.remove()
      },
    }
  }
}

/**
 * Puts CSS where the client can see it: inside the shadow root when there is
 * one, and nowhere otherwise (the React path already has the stylesheet on the
 * page, and a second copy would only double the bytes).
 */
function mountStyles(root, sheets) {
  const css = sheets.filter((sheet) => typeof sheet === 'string' && sheet.trim() !== '').join('\n')
  const scope = root.getRootNode?.()

  if (!css || !scope || scope === document) {
    return null
  }

  const style = document.createElement('style')
  style.setAttribute('data-ho-client', '')
  style.textContent = css
  scope.append(style)
  return style
}
