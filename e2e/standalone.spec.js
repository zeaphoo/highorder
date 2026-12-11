import { expect, test } from '@playwright/test'

/**
 * The standalone app, served by the runtime: page, assets and protocol on one
 * origin.
 *
 * Playwright's locators pierce open shadow roots, which is exactly what makes
 * these assertions meaningful: `.ho-panel` only exists inside the shadow root,
 * so finding it proves the stylesheet was injected and the renderer mounted.
 */

const shell = (page) => page.locator('highorder-app').first()
const app = (page) => shell(page).locator('[data-testid="highorder-app"]')

test('serves the app itself, with the client inside the element', async ({ page }) => {
  const response = await page.goto('/')
  expect(response.status()).toBe(200)
  expect(response.headers()['content-type']).toContain('text/html')

  // The client renders into the element's shadow root, styled by the sheet the
  // renderer injected (document CSS cannot cross the boundary).
  await expect(app(page)).toBeVisible()
  await expect(shell(page).locator('.ho-panel').first()).toBeVisible()
  await expect(shell(page).locator('.ho-badge')).toContainText('未连接')
})

test('a deep link is the app, not a 404', async ({ page }) => {
  const response = await page.goto('/inbox/42')

  expect(response.status()).toBe(200)
  await expect(app(page)).toBeVisible()
})

test('the protocol path answers in JSON, not with the page', async ({ request }) => {
  const response = await request.get('/api/v1/nope')

  expect(response.status()).toBe(404)
  expect(response.headers()['content-type']).toContain('json')
  expect(await response.json()).toEqual({ error: 'no such operation' })
})

test('a theme from the URL reaches the skins', async ({ page }) => {
  await page.goto('/?theme=dark')

  const root = app(page)
  await expect(root).toHaveAttribute('data-theme', 'dark')
  await expect(root).toHaveAttribute('data-design', 'plain')

  // The design language is not decoration: the plain design draws a track and
  // hides the ASCII bar, and this is the only place that can be checked.
  const tree = page.locator('highorder-app').nth(1)
  await expect(tree.locator('.ho-progress__track').first()).toBeVisible()
  await expect(tree.locator('.ho-progress__ascii').first()).toBeHidden()
})

test('a terminal theme draws the ASCII progress instead', async ({ page }) => {
  await page.goto('/?theme=jarvis')

  const tree = page.locator('highorder-app').nth(1)
  await expect(tree.locator('.ho-progress__ascii').first()).toBeVisible()
  await expect(tree.locator('.ho-progress__track').first()).toBeHidden()
})

test('the picker drives both instances', async ({ page }) => {
  await page.goto('/')

  await page.getByLabel('theme').selectOption('amber')

  for (const index of [0, 1]) {
    await expect(page.locator('highorder-app').nth(index)).toHaveAttribute('theme', 'amber')
  }
  await expect(page.locator('.app-shell')).toHaveAttribute('data-theme', 'amber')
})

test('a tree is drawn from the protocol, with its objects mapped', async ({ page }) => {
  await page.goto('/')

  const tree = page.locator('highorder-app').nth(1)
  await expect(tree.locator('h2.ho-title')).toHaveText('Open work')
  await expect(tree.getByText('ACTIVE')).toBeVisible()
  // The header is uppercased by CSS, so the text itself keeps its case.
  await expect(tree.locator('[data-ho="DataTable"] th').first()).toHaveText('Title')
  await expect(tree.locator('[data-ho="PlainText"]')).toBeVisible()

  // And the newer objects: tabs, a chart drawn as SVG, a static table.
  await expect(tree.locator('.ho-tabs__tab--active')).toHaveText('Overview')
  await expect(tree.locator('.ho-chart__svg polyline')).toHaveCount(1)
  await expect(tree.locator('[data-ho="TableView"] td').first()).toHaveText('parse')
})

test('a recording can drive the client without a server', async ({ page }) => {
  await page.goto('/?source=fixture')

  // `hello` is served by the fixture transport, so the state machine reaches
  // "connected" without anything listening on the network.
  await shell(page).getByRole('button', { name: '连接' }).click()

  await expect(shell(page).locator('.ho-badge').first()).toContainText('已连接')
})

test('health is JSON, and the reserved prefix never falls back to the page', async ({ request }) => {
  const health = await request.get('/health')
  expect(health.status()).toBe(200)
  expect(health.headers()['content-type']).toContain('json')
  expect(await health.json()).toEqual({ status: 'ok' })

  const reserved = await request.get('/_ho/nope')
  expect(reserved.status()).toBe(404)
  expect(reserved.headers()['content-type']).toContain('json')
  expect(await reserved.json()).toEqual({ error: 'no such operation' })
})

test('serves the script the entry HTML points at', async ({ request }) => {
  const entry = await request.get('/')
  const html = await entry.text()
  const script = /<script[^>]+src="([^"]+)"/.exec(html)?.[1]

  expect(script).toBeTruthy()
  const asset = await request.get(script)
  expect(asset.status()).toBe(200)
  expect(asset.headers()['content-type']).toContain('javascript')
  expect(await asset.text()).not.toBe('')
})

test('a deep link keeps the query that selected the theme', async ({ page }) => {
  await page.goto('/inbox/42?theme=jarvis')

  const app = shell(page).locator('[data-testid="highorder-app"]')
  await expect(app).toHaveAttribute('data-theme', 'jarvis')
  // The route is client state, not a server 404: the app still owns the path.
  expect(new URL(page.url()).pathname).toBe('/inbox/42')
})
