import { defineConfig } from 'vite'
import path from 'path'

/**
 * Source-only package: the application bundles it (and the embed build is the
 * app's, not this package's), so there is no library build here to get out of
 * step with the source. What is left is the dev page for the shell — the
 * framework-free element showing its placeholder — and the tests.
 */
export default defineConfig({
  server: {
    port: 5174,
  },
  test: {
    environment: 'jsdom',
    include: ['tests/**/*.test.js'],
  },
  resolve: {
    alias: { '@': path.resolve(__dirname, 'src') },
  },
})
