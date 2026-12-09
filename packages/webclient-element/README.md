# @highorder/webclient-element

`<highorder-app>` — the embedding surface. One element per instance, a shadow
root, no globals:

- no global CSS, no global variables, no global singletons;
- one state bag per instance (two elements on a page are independent, and may
  run two themes);
- no history API writes, no service worker, no portals into `document.body`;
- the host talks to it through attributes, properties, methods and events only.

The element itself draws a placeholder. The real UI is a **renderer** plugged
into it, which is how `@highorder/webclient-react` is attached.

## Use

```js
import { defineElement, RENDER_SLOT, EVENTS } from '@highorder/webclient-element'
import { createElementRenderer } from '@highorder/webclient-react'

import themeCss from '@highorder/webclient-theme-shenkong/theme.css?inline'

defineElement()

const app = document.querySelector('highorder-app')
app[RENDER_SLOT] = createElementRenderer()

// Optional: the pack's colours do reach the element through inherited custom
// properties (see below); passing the stylesheet as well brings the rest of the
// pack — the corner notches, the geometry tokens.
app[RENDER_SLOT] = createElementRenderer({ styles: themeCss })
```

```html
<highorder-app
  theme="jarvis"
  design="terminal"
  locale="zh"
  endpoint="http://localhost:8080"
></highorder-app>
```

## API

Attributes: `endpoint`, `locale`, `theme`, `design`. Property: `tree`.

`tree` is a render-protocol node from `@highorder/webclient-core` — an object,
so it is a property and never an attribute:

```js
import { el } from '@highorder/webclient-core'

app.tree = el('Page', {}, [
  el('Title', { title: 'Open work' }),
  el('Button', { text: 'Run' }),
])
app.tree = null   // back to the client's own shell
```

Methods: `configure(partial)` (merges options, reflects what is an attribute),
`destroy()`, and the read-only `options` / `instanceId`.

Events, all `composed` so they cross the shadow boundary:

| event | `detail` |
|---|---|
| `highorder:ready` | `{ options }` — once, when the element is connected |
| `highorder:change` | `{ options }` — after any option change |
| `highorder:error` | `{ error }` — a renderer that threw, not the host page's problem |
| `highorder:action` | `{ type, props }` — an object was used (see below) |

`highorder:action` is how a drawn tree talks back: the payload is the object's
Hola name and its properties, not a closure, so it can be serialized and sent to
a backend.

## Styling, and why it is two mechanisms

A document stylesheet does not cross a shadow root, so the client cannot be
styled from outside. Hence:

1. **The client's stylesheet is injected** into the shadow root by the React
   renderer, automatically. Nothing to configure.
2. **Theme values travel by inheritance**: custom properties do cross a shadow
   boundary, so the theme pack also matches `highorder-app[theme="…"]`. Loading
   the pack's `theme.css` on the page is enough for an embedded instance to be
   themed — including two instances running two themes.

If you would rather have everything inside the shadow root (the pack's notches
and geometry tokens too), pass the pack's CSS as `styles`, as shown above.
