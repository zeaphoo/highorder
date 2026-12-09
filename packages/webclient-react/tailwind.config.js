/**
 * Tailwind v4 reads this file only because src/style.css opts in with `@config`.
 *
 * Why it exists at all: the embeddable client must not ship Tailwind's
 * preflight (it would reset the host page), so style.css imports the `theme`
 * and `utilities` layers individually — and v4 accepts `prefix(...)` only on
 * the full `@import "tailwindcss"`. The JS config is the supported way to
 * carry that one setting into a partial import.
 *
 * v4 syntax note: the separator is `:`, so utilities read `ho:flex`.
 */
export default {
  prefix: 'ho',
}
