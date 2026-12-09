import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

/**
 * This package ships source, not a bundle: the application compiles it, and the
 * custom element loads `createElementRenderer` from it. No Tailwind plugin here
 * either — the client's stylesheet is plain CSS (see `src/style.css`), because
 * it has to survive being injected into a shadow root as a string.
 */
export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    include: ['tests/**/*.test.jsx'],
    // The stylesheet is part of what the element path relies on (`?inline`), so
    // the tests compile it instead of stubbing it to an empty string.
    css: true,
  },
})
