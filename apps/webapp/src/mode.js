/**
 * Which app is running.
 *
 * One app, three shapes — the difference is a build mode plus one query
 * parameter, never a second client:
 *
 *   standalone (default)  served by `highorder --assets`; talks HTTP, same origin
 *   simulator             same page + a dev chrome, and records instead of HTTP
 *   embed                 a library build: one script that registers the element
 *
 * `?source=` overrides where data comes from at runtime, which is what makes the
 * simulator useful: the same UI against a recording or against a live server.
 */

const params = new URLSearchParams(window.location.search)

/** The Vite mode: `production`, `development`, `simulator` or `embed`. */
export const MODE = import.meta.env.MODE

/** `http` (the runtime) or `fixture` (a recording). */
export const SOURCE = params.get('source') ?? (MODE === 'simulator' ? 'fixture' : 'http')

/** Whether the dev chrome is part of this build at all. */
export const SIMULATOR = MODE === 'simulator'

/** Deep-linkable theme, so a screenshot or a bug report can name one. */
export function themeFromUrl() {
  return params.get('theme')
}
