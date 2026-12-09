import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

export default defineConfig({
  plugins: [react(), tailwindcss()],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rollupOptions: {
      // Two pages: the React path (index.html) and the embedding path
      // (element.html), which is the one worth keeping buildable.
      input: { main: 'index.html', element: 'element.html' },
    },
  },
  test: {
    environment: 'jsdom',
    include: ['tests/**/*.test.jsx'],
    // The stylesheet is part of what the element path relies on (`?inline`), so
    // the tests compile it instead of stubbing it to an empty string.
    css: true,
  },
})
