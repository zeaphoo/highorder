import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

export default defineConfig({
  // The client's CSS is Tailwind v4 (`@import "tailwindcss/theme.css"` …), so the
  // host app that compiles it needs the plugin too — the package ships source
  // CSS, not a prebuilt stylesheet.
  plugins: [react(), tailwindcss()],
  server: {
    port: 5173,
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
})
