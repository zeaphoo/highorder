import { expect, test } from '@playwright/test'

/**
 * The simulator build: the same app plus its dev chrome.
 *
 * The chrome only observes — the call log is the transport's, the events are the
 * element's — so these assertions are also a test of the seam a real host uses.
 */

const shell = (page) => page.locator('highorder-app').first()
const chrome = (page) => page.locator('aside.sim')

test('ships the chrome, and only in this build', async ({ page }) => {
  await page.goto('/')

  await expect(chrome(page)).toBeVisible()
  await expect(chrome(page)).toContainText('fixture')
  await expect(chrome(page)).toContainText('nothing sent yet')
})

test('records the connection against the fixture transport', async ({ page }) => {
  await page.goto('/')

  await shell(page).getByRole('button', { name: '连接' }).click()

  // The state machine reaches "connected" from the recording…
  await expect(shell(page).locator('.ho-badge').first()).toContainText('已连接')
  // …and the chrome shows the call that got it there.
  await expect(chrome(page).locator('[data-sim="calls"] .sim__log')).toContainText('hello')
})

test('reports the events the element emits', async ({ page }) => {
  await page.goto('/')

  // Changing a theme is an option change, which the element announces.
  await page.getByLabel('theme').selectOption('kanagawa-dark')

  const events = chrome(page).locator('[data-sim="events"]')
  await expect(events).toContainText('highorder:change')
  await expect(events).toContainText('kanagawa-dark')
})
