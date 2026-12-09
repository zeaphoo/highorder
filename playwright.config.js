import { defineConfig } from '@playwright/test'

/**
 * The smoke suite: a real browser against the real server.
 *
 * The 95 unit tests never open one — they run components in jsdom and CSS as
 * text. What they cannot see is everything this file is for: a shadow root that
 * was styled, a theme that arrived by inheritance, a deep link that the server
 * answered with the app instead of a 404, a fixture that drove the client.
 *
 * Both projects talk to the actual Rust binary (`--assets`), which is the
 * product path: one origin for page, assets and protocol.
 *
 *   pnpm test:e2e
 */

// The binary, not `cargo run`: two of them would contend for cargo's build lock
// and the second server would never start. `pnpm test:e2e` builds it first.
const server = (port, assets) => ({
  command: `./target/debug/highorder --port ${port} --assets ${assets}`,
  url: `http://127.0.0.1:${port}/health`,
  timeout: 60_000,
  reuseExistingServer: !process.env.CI,
})

export default defineConfig({
  testDir: './e2e',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['github'], ['list']] : [['list']],

  use: {
    trace: 'retain-on-failure',
  },

  webServer: [
    // `pnpm test:e2e` builds the binary and both app directories first.
    server(4401, 'apps/webapp/dist'),
    server(4402, 'apps/webapp/dist-sim'),
  ],

  projects: [
    {
      name: 'standalone',
      testMatch: /standalone\.spec\.js/,
      use: { baseURL: 'http://127.0.0.1:4401' },
    },
    {
      name: 'simulator',
      testMatch: /simulator\.spec\.js/,
      use: { baseURL: 'http://127.0.0.1:4402' },
    },
  ],
})
