import fs from 'node:fs'
import path from 'node:path'
import { describe, expect, it } from 'vitest'

import { defaultComponents } from '../src/render/components.jsx'

/**
 * The contract between the server's render tree and this client is a set of
 * names, and the corpus is where those names come from in practice. This test
 * reads the Page golden files and the UI reference, then requires every UI
 * object the server actually emits to have a component here — an object only
 * "supported" by falling through to `Unknown` is not a mapping.
 */
const root = path.resolve(process.cwd(), '../..')
const pagesDir = path.join(root, 'crates/highorder_core/tests/pages')
const reference = path.join(root, 'docs/hola/ui-objects.md')

function documentedObjects() {
  const text = fs.readFileSync(reference, 'utf8')
  const beforeStyle = text.slice(0, text.indexOf('## 4. Style'))
  const names = new Set()

  for (const line of beforeStyle.split('\n')) {
    const match = /^\| `([A-Za-z0-9]+)`/.exec(line)
    if (match) names.add(match[1])
  }

  names.add('Separator')
  return names
}

function emittedObjects() {
  const names = new Set()

  for (const file of fs.readdirSync(pagesDir).filter((name) => name.endsWith('.hola'))) {
    const text = fs.readFileSync(path.join(pagesDir, file), 'utf8')
    for (const match of text.matchAll(/\b([A-Z][A-Za-z0-9_]*)\s*\{/g)) {
      names.add(match[1])
    }
  }

  return names
}

const documented = documentedObjects()
const emitted = [...emittedObjects()].filter((name) => documented.has(name)).sort()

describe('Page golden names', () => {
  it('covers at least 30 documented UI objects', () => {
    expect(emitted.length).toBeGreaterThanOrEqual(30)
  })
})

describe.each(emitted)('%s', (name) => {
  it('has a component instead of Unknown', () => {
    expect(defaultComponents[name]).toBeTypeOf('function')
  })
})
