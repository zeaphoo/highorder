/**
 * The skins — the components the client draws with.
 *
 * They are deliberately dumb: no state, no data access, no i18n. The render
 * layer maps Hola objects (`Card`, `Button`, `Tag`, `Progressbar`, …) onto
 * these, and a theme pack changes how they look without any of them changing.
 *
 * Everything they style with is the `--ho-*` contract in `src/style.css`, so
 * they work with the built-in palette and with a pack, and the pack is optional.
 */

import { useEffect, useState } from 'react'

const cx = (...parts) => parts.filter(Boolean).join(' ')

const TONES = ['active', 'scanning', 'warning', 'critical', 'offline']

/** The glyph each state gets in the terminal design. */
const GLYPHS = {
  active: '●',
  scanning: '●',
  warning: '!',
  critical: '✕',
  offline: '○',
}

/* ── Panel ───────────────────────────────────────────────────────────── */

/**
 * The box everything sits in. `notch` cuts the top-left/bottom-right corners —
 * the terminal pack supplies the clip path, and without a pack the panel keeps
 * its radius instead.
 */
export function Panel({ title, actions, notch = false, className = '', children, ...rest }) {
  return (
    <section
      className={cx('ho-panel', notch && 'ho-panel--notch', className)}
      {...rest}
    >
      {(title || actions) && (
        <header className="ho-panel__head">
          {title ? <h2 className="ho-panel__title">{title}</h2> : <span />}
          {actions ? <div className="ho-panel__actions">{actions}</div> : null}
        </header>
      )}
      <div className="ho-panel__body">{children}</div>
    </section>
  )
}

/* ── Button ──────────────────────────────────────────────────────────── */

export function Button({ variant = 'ghost', size = 'md', className = '', ...rest }) {
  return (
    <button
      type="button"
      className={cx('ho-btn', `ho-btn--${variant}`, size === 'sm' && 'ho-btn--sm', className)}
      {...rest}
    />
  )
}

/* ── Badge ───────────────────────────────────────────────────────────── */

/**
 * A state tag. `scanning` blinks its glyph, which is the only animation the
 * client has on purpose: it means "still working on it".
 */
export function Badge({ tone = 'active', glyph, className = '', children, ...rest }) {
  const value = TONES.includes(tone) ? tone : 'active'
  const mark = glyph ?? GLYPHS[value]

  return (
    <span className={cx('ho-badge', `ho-badge--${value}`, className)} {...rest}>
      {mark ? (
        <span aria-hidden="true" className={cx(value === 'scanning' && 'ho-badge__glyph--blink')}>
          {mark}
        </span>
      ) : null}
      {children}
    </span>
  )
}

/* ── StatusText ──────────────────────────────────────────────────────── */

/** A labelled value on one line — Hola's `StatusText`. */
export function StatusText({ label, tone, className = '', children, ...rest }) {
  return (
    <div className={cx('ho-status', tone && `ho-status--${tone}`, className)} {...rest}>
      {label ? <span className="ho-status__label">{label}</span> : null}
      <span className="ho-status__value">{children}</span>
    </div>
  )
}

/* ── Separator ───────────────────────────────────────────────────────── */

export function Separator({ label, vertical = false, className = '' }) {
  if (vertical) {
    return <span role="separator" aria-orientation="vertical" className={cx('ho-sep--vertical', className)} />
  }

  if (!label) {
    return <span role="separator" className={cx('ho-sep', className)}>
      <span className="ho-sep__line" />
    </span>
  }

  return (
    <div role="separator" className={cx('ho-sep', className)}>
      <span className="ho-sep__line" />
      <span className="ho-sep__label">{label}</span>
      <span className="ho-sep__line" />
    </div>
  )
}

/* ── Progress ────────────────────────────────────────────────────────── */

/**
 * Both renderings are in the DOM and CSS picks one: `[===   ]` in the terminal
 * design, a track and fill in the plain one.
 */
export function Progress({ value = 0, label, showValue = true, className = '', ...rest }) {
  const pct = Math.min(Math.max(Number(value) || 0, 0), 100)
  const filled = Math.round((pct / 100) * 20)

  return (
    <div className={cx('ho-progress', className)} {...rest}>
      {label ? <span className="ho-progress__label">{label}</span> : null}
      <div
        className="ho-progress__row"
        role="progressbar"
        aria-valuenow={Math.round(pct)}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-label={label || undefined}
      >
        <span className="ho-progress__ascii" aria-hidden="true">
          <span className="ho-progress__bracket">[</span>
          <span>{'='.repeat(filled) + ' '.repeat(20 - filled)}</span>
          <span className="ho-progress__bracket">]</span>
        </span>
        <span className="ho-progress__track" aria-hidden="true">
          <span className="ho-progress__fill" style={{ width: `${pct}%` }} />
        </span>
        {showValue ? <span className="ho-progress__value">{Math.round(pct)}%</span> : null}
      </div>
    </div>
  )
}

/* ── Spinner ─────────────────────────────────────────────────────────── */

const FRAMES = ['|', '/', '-', '\\']

/** ASCII frames in the terminal design, an SVG ring in the plain one. */
export function Spinner({ label, className = '' }) {
  const [frame, setFrame] = useState(0)

  useEffect(() => {
    const id = setInterval(() => setFrame((f) => (f + 1) % FRAMES.length), 120)
    return () => clearInterval(id)
  }, [])

  return (
    <span role="status" aria-label={label || 'Loading'} className={cx('ho-spinner', className)}>
      <span className="ho-spinner__frames" aria-hidden="true">
        {FRAMES[frame]}
      </span>
      <svg className="ho-spinner__ring" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <circle cx="12" cy="12" r="9" stroke="currentColor" strokeWidth="3" opacity="0.25" />
        <path d="M21 12a9 9 0 0 0-9-9" stroke="currentColor" strokeWidth="3" strokeLinecap="round" />
      </svg>
      {label ? <span className="ho-spinner__label">{label}</span> : null}
    </span>
  )
}

/* ── Form controls ───────────────────────────────────────────────────── */

export function Field({ label, hint, htmlFor, className = '', children }) {
  return (
    <div className={cx('ho-field', className)}>
      {label ? (
        <label className="ho-field__label" htmlFor={htmlFor}>
          {label}
        </label>
      ) : null}
      {children}
      {hint ? <span className="ho-field__hint">{hint}</span> : null}
    </div>
  )
}

export function Input({ className = '', ...rest }) {
  return <input className={cx('ho-input', className)} {...rest} />
}

export function Select({ className = '', children, ...rest }) {
  return (
    <select className={cx('ho-select', className)} {...rest}>
      {children}
    </select>
  )
}
