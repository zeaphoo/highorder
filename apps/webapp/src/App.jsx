import { useState } from 'react'

import {
  Badge,
  Button,
  Field,
  HighOrderApp,
  Input,
  Panel,
  Progress,
  Select,
  Separator,
  Spinner,
  StatusText,
} from '@highorder/webclient-react'
import {
  THEMES,
  DEFAULT_THEME,
  designForTheme,
  isThemeId,
} from '@highorder/webclient-theme-shenkong'

// The pack's stylesheet. It only supplies variables, so importing it here is what
// turns the client's `.ho-app` into one of the ten shenkong looks; without it the
// client keeps its built-in light/dark palette.
import '@highorder/webclient-theme-shenkong/theme.css'

/**
 * The app shell. It consumes @highorder/webclient-react directly (React prop
 * path), while third-party embeds will consume the same package through
 * <highorder-app> + createElementRenderer() (element path).
 *
 * The theme picker is the embedding story in miniature: `theme` is one
 * attribute, and both this page and the client inside it follow it — the shell
 * is a `.ho-app` as well, so the palette variables are inherited rather than
 * configured twice.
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

  return (
    <div className="ho-app app-shell" data-theme={theme} data-design={design}>
      <main className="page">
        <header className="page__header">
          <h1>HighOrder</h1>
          <p>前后端一体的编程语言 — webapp 骨架</p>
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
          <span className="page__design" title="the design language this theme implies">
            {design}
          </span>
        </section>

        <section className="page__client">
          {/* The frame reads the pack's own tokens (`--surface`, `--border`, …),
              so it follows the picker without knowing about the client at all. */}
          <div className="page__frame">
            <HighOrderApp endpoint={endpoint} locale={locale} theme={theme} design={design} />
          </div>
        </section>

        <section className="page__client">
          {/* The skins, in every state — the quickest way to see what a theme
              does to the parts, not just to the background. */}
          <Panel
            notch
            title="Skins"
            actions={<Badge tone="active">primitives</Badge>}
          >
            <div className="ho:flex ho:flex-wrap ho:gap-2">
              <Badge tone="active">ACTIVE</Badge>
              <Badge tone="scanning">SCANNING</Badge>
              <Badge tone="warning">WARNING</Badge>
              <Badge tone="critical">CRITICAL</Badge>
              <Badge tone="offline">OFFLINE</Badge>
            </div>

            <Separator label="buttons" />
            <div className="ho:flex ho:flex-wrap ho:gap-2">
              <Button variant="primary">EXEC</Button>
              <Button>GHOST</Button>
              <Button variant="danger">ABORT</Button>
              <Button variant="primary" size="sm">
                SM
              </Button>
            </div>

            <Separator label="progress" />
            <Progress value={68} label="load" />
            <Progress value={12} showValue={false} />

            <Separator label="status" />
            <StatusText label="link" tone="active">
              online
            </StatusText>
            <StatusText label="queue" tone="offline">
              0 jobs
            </StatusText>

            <Separator label="waiting" />
            <Spinner label="polling" />

            <Separator label="input" />
            <Field label="name" htmlFor="demo-name">
              <Input id="demo-name" defaultValue="hola" />
            </Field>
            <Field label="locale" htmlFor="demo-locale" hint="native select, styled">
              <Select id="demo-locale" defaultValue="zh">
                <option value="zh">zh</option>
                <option value="en">en</option>
              </Select>
            </Field>
          </Panel>
        </section>

        <footer className="page__footer">
          React 路径：apps/webapp 直接渲染组件。嵌入路径：<code>&lt;highorder-app&gt;</code> +
          <code>createElementRenderer()</code> 挂到 shadow root。
        </footer>
      </main>
    </div>
  )
}
