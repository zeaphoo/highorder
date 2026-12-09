import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

import { describe, expect, it } from 'vitest'

import { DEFAULT_THEME, DESIGNS, THEMES, THEME_IDS, designForTheme, isThemeId } from '../src/themes.js'
import { buildThemesCss, readGeneratedCss } from '../scripts/build-themes.mjs'

const srcDir = join(dirname(fileURLToPath(import.meta.url)), '..', 'src')

/** Comments would otherwise look like selector text. */
const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, '')

/**
 * Every selector in a stylesheet, leaving out at-rules. Enough to police this
 * pack, which is a list of flat rules.
 */
function selectorsOf(css) {
    return [...strip(css).matchAll(/([^{}]+)\{/g)]
        .map((match) => match[1].trim())
        .filter((selector) => !selector.startsWith('@'))
        .flatMap((selector) => selector.split(',').map((part) => part.trim()))
        .filter(Boolean)
}

describe('theme data', () => {
    it('has a unique id, a label and a known design for every theme', () => {
        expect(THEME_IDS).toHaveLength(new Set(THEME_IDS).size)

        for (const theme of THEMES) {
            expect(theme.label).toBeTypeOf('string')
            expect(theme.label.length).toBeGreaterThan(0)
            expect(DESIGNS).toContain(theme.design)
        }
    })

    it('agrees with the helpers built on top of it', () => {
        expect(isThemeId(DEFAULT_THEME)).toBe(true)
        expect(isThemeId('nope')).toBe(false)

        for (const theme of THEMES) {
            expect(designForTheme(theme.id)).toBe(theme.design)
        }

        // Unknown ids fall back rather than throwing: an embedder can set any
        // attribute value and must still get a usable design.
        expect(designForTheme('nope')).toBe('terminal')
    })
})

describe('generated stylesheet', () => {
    const css = buildThemesCss()

    it('is committed and not stale', () => {
        // Run `pnpm run build:themes` after editing src/themes.js.
        expect(readGeneratedCss()).toBe(css)
    })

    it('has one block per theme, including the default', () => {
        for (const id of THEME_IDS) {
            expect(css).toContain(`.ho-app[data-theme="${id}"],`)
            expect(css).toContain(`highorder-app[theme="${id}"] {`)
        }

        expect(css.match(/^\.ho-app\[data-theme=/gm)).toHaveLength(THEMES.length)
    })

    it('bridges every theme onto the palette the client reads', () => {
        for (const theme of THEMES) {
            const block = css.slice(css.indexOf(`.ho-app[data-theme="${theme.id}"],`))
            const body = block.slice(0, block.indexOf('}\n') + 1)

            expect(body).toContain(`--ho-palette-bg: ${theme.tokens.background};`)
            expect(body).toContain(`--ho-palette-fg: ${theme.tokens['text-secondary']};`)
            expect(body).toContain(`--ho-palette-accent: ${theme.tokens['accent-primary']};`)
            expect(body).toContain(`--ho-palette-radius: ${theme.tokens.radius};`)
            expect(body).toContain(`color-scheme: ${theme.dark ? 'dark' : 'light'};`)
        }
    })
})

describe('scoping — the pack must stay embeddable', () => {
    const stylesheets = readdirSync(srcDir).filter((name) => name.endsWith('.css'))

    it('has stylesheets to check', () => {
        expect(stylesheets).toContain('theme.css')
        expect(stylesheets).toContain('themes.generated.css')
    })

    it('never touches :root, html, body or a bare element', () => {
        for (const name of stylesheets) {
            const selectors = selectorsOf(readFileSync(join(srcDir, name), 'utf8'))

            for (const selector of selectors) {
                // The client is embedded: one element on somebody else's page,
                // possibly next to another instance with another theme. The
                // custom element is allowed because its custom properties
                // inherit into its own shadow root and nowhere else.
                expect(selector, `${name}: ${selector}`).toMatch(/^(\.ho-app|highorder-app)\b/)
                expect(selector, `${name}: ${selector}`).not.toMatch(/:root\b/)
            }
        }
    })

    it('keeps the generated blocks scoped, not global', () => {
        for (const selector of selectorsOf(readGeneratedCss())) {
            expect(selector).toMatch(/^(\.ho-app|highorder-app)\[(data-)?theme="[\w-]+"\]$/)
        }
    })

    it('themes the element host as well as the client root', () => {
        // The attribute on the host is the element's own `theme`, not
        // `data-theme`: that one belongs to `.ho-app`.
        // Document stylesheets cannot cross a shadow root, but custom properties
        // inherit through one — so the element's own palette comes from here.
        for (const id of THEME_IDS) {
            expect(readGeneratedCss()).toContain(`highorder-app[theme="${id}"]`)
        }
    })
})
