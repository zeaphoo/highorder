# @highorder/webclient-theme-shenkong

The shenkong look — phosphor terminal, sci-fi, cassette futurism — for the
HighOrder web client. Ten themes, one design language switch, no component
code: the pack supplies **variables** and the client follows.

Ported from [SHENKONG/UI](https://github.com/zeaphoo/shenkong-ui) (and, before
it, the copy in `~/workspace/keendash/web`). The token vocabulary is kept
identical to upstream so the two can be diffed; only the scoping differs.

## Use

```js
import '@highorder/webclient-react'
import '@highorder/webclient-theme-shenkong/theme.css'   // after the client

import { THEMES, DEFAULT_THEME, designForTheme } from '@highorder/webclient-theme-shenkong'
```

Then hand the id to the client, as a prop or as an attribute on the element:

```jsx
<HighOrderApp theme="jarvis" design={designForTheme('jarvis')} />
<highorder-app theme="amber" design="terminal"></highorder-app>
```

`theme` values: `jarvis` (default), `jarvis-light`, `sci-fi`, `amber`,
`teal-city`, `kanagawa-dark`, `neon-pink`, `tucan`, `dark`, `light`.
`design` is `terminal` or `plain`, and each theme implies one
(`designForTheme`) — it is what the component skins will read to draw ASCII
glyphs versus conventional ones.

## How it plugs in

The client's own styling contract is `--ho-*`, declared once as

```css
--ho-color-bg: var(--ho-palette-bg, #ffffff);
```

so a pack only answers "what colour is this here?" by setting `--ho-palette-*`.
Because a custom property is resolved where it is *used*, that works whichever
stylesheet loads first. The one exception is a theme id the client also ships
itself (`light`, `dark`): both set the same variables, so import the pack last.

The pack's own vocabulary (`--background`, `--surface`, `--border`,
`--text-muted`, `--accent-primary`, `--glow-green`, …) is the same one the
component skins will use, and the app's own chrome can use it directly.

## Files

| file | what it is |
|---|---|
| `src/themes.js` | the data: contract, ten themes, design language per theme |
| `src/themes.generated.css` | generated `.ho-app[data-theme="…"]` blocks, one per theme |
| `src/bridge.css` | maps the pack's tokens onto `--ho-palette-*` |
| `src/tokens.css` | non-colour plumbing: border width, corner-notch clip paths |
| `src/fonts.css` | self-hosted IBM Plex Mono / Space Mono (`local()` first) |
| `src/fonts/` | the WOFF2 subsets + `OFL.txt` |
| `src/theme.css` | the whole pack in one import |

`theme.css` is a convenience; import the pieces if you want the colours without
the fonts, or one theme without the other nine.

## Editing a theme

`src/themes.js` is the source of truth. After changing it:

```bash
pnpm --filter @highorder/webclient-theme-shenkong build:themes
```

The generated CSS is committed, and a test fails if it is stale. Two invariants
are enforced by that test:

- every theme defines **every** token in `CONTRACT` and no unknown ones;
- every selector in the pack starts with `.ho-app` — never `:root`, never a
  bare element. The client is embedded in somebody else's page, possibly next
  to another instance running another theme.

## How the client uses it

The skins live in `@highorder/webclient-react` (`src/skin/`) and read the
`--ho-*` contract only, so they render with this pack, with the client's
built-in palette, or with a host's own colours:

| pack token | contract token | what it paints |
|---|---|---|
| `--background` | `--ho-color-bg` | page and panels |
| `--surface-raised` | `--ho-color-surface` | panel headers, inputs |
| `--text-secondary` | `--ho-color-fg` | body text |
| `--text-muted` | `--ho-color-muted` | labels, eyebrow text |
| `--border` | `--ho-color-border` | hairlines |
| `--accent-primary` | `--ho-color-accent`, `--ho-color-success` | buttons, badges, progress |
| `--text-warning` / `--text-danger` | `--ho-color-warning` / `--ho-color-danger` | warnings, errors |
| `--glow-green` / `--glow-red` | `--ho-glow-accent` / `--ho-glow-danger` | focus and hover glows |
| `--text-glow-green` | `--ho-text-glow-accent` | phosphor text |
| `--radius` | `--ho-radius` | corners (0 in the terminal themes) |

`design` also reaches the skins: `[data-design="plain"]` renders the plain
variants (progress track instead of `[=== ]`, an SVG ring instead of ASCII
frames, rounded corners instead of the notch).

## Not here yet

- **Tailwind utility aliases** (`ho:bg-surface`, `ho:text-muted`). A `@theme`
  block only feeds the compilation whose stylesheet imports
  `tailwindcss/utilities.css`, so wiring them means deciding who owns the
  Tailwind root — the host application. Until then skins use `var(--surface)`.
- **The element path's notches.** An embedded instance is themed by inheritance
  (`highorder-app[theme="…"]` in the generated blocks), and the client's
  stylesheet is injected into the shadow root by the React renderer. What does
  *not* cross the boundary is this pack's non-colour plumbing
  (`--clip-corner-*`, `--border-width`) — pass `theme.css?inline` to
  `createElementRenderer({ styles })` if you want the notches inside, or accept
  square panels there.
- **More of the object set.** Table, tabs, menu, select-as-popup, charts… The
  primitives present are the ones the client's own shell needed.
