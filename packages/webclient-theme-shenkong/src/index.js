/**
 * @highorder/webclient-theme-shenkong — the shenkong look for the HighOrder
 * web client.
 *
 * Two halves:
 *   - data (`src/themes.js`), from which `src/themes.generated.css` is built;
 *   - CSS (`src/theme.css`), which supplies the variables the client reads.
 *
 * The CSS is opt-in, so the client stays themeable by a host that does not want
 * this look:
 *
 *   import '@highorder/webclient-react'
 *   import '@highorder/webclient-theme-shenkong/theme.css'
 *
 * This module is the data half, for building a theme picker: the ids, their
 * labels and the design language each one implies.
 */

export {
  CONTRACT,
  DEFAULT_THEME,
  DESIGNS,
  THEMES,
  THEME_IDS,
  designForTheme,
  isThemeId,
} from './themes.js'

/** `[{ id, label }]`, in menu order, for a plain <select>. */
export function themeOptions() {
  return THEMES.map(({ id, label }) => ({ id, label }))
}
