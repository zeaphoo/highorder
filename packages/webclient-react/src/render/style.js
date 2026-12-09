/**
 * Hola's `style` object is a free-form bag, not CSS. This maps the part of it
 * that has an unambiguous meaning in a browser — the rest is ignored on purpose
 * rather than guessed at, and the list of what is honored is below.
 *
 * Honored: `padding`, `margin`, `width`, `height`, `color`, `background`,
 * `border`, `shadow`, `align` (cross axis), `justify` (main axis), `size_hint`
 * (flex weight), `text_align`.
 *
 * Not honored yet: `size`, `tags`, `content_tags` — those are skins' business
 * (they select a visual variant), and no skin reads them so far.
 */

const LENGTHS = new Set(['padding', 'margin', 'width', 'height'])

/** `12` → `12px`; `"var(--x)"`, `"50%"`, `"1rem"` pass through. */
function length(value) {
  return typeof value === 'number' ? `${value}px` : value
}

export function styleToCss(style) {
  if (!style || typeof style !== 'object') {
    return undefined
  }

  const css = {}
  const set = (key, value) => {
    if (value !== undefined && value !== null && value !== '') {
      css[key] = value
    }
  }

  for (const [key, value] of Object.entries(style)) {
    if (LENGTHS.has(key)) {
      set(key, length(value))
      continue
    }

    switch (key) {
      case 'color':
        set('color', value)
        break
      case 'background':
        set('background', value)
        break
      case 'border':
        set('border', value)
        break
      case 'shadow':
        set('boxShadow', value)
        break
      case 'align':
        // Cross-axis alignment of a Row/Column.
        set('alignItems', value)
        break
      case 'justify':
        set('justifyContent', value)
        break
      case 'text_align':
        set('textAlign', value)
        break
      case 'size_hint':
        // Layout weight: the same meaning as CSS `flex-grow`.
        set('flexGrow', Number(value) || undefined)
        break
      default:
        // Unknown key: ignored, see the note above.
        break
    }
  }

  return Object.keys(css).length > 0 ? css : undefined
}
