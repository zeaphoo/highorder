import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

/**
 * One app, three build shapes:
 *
 *   vite build                      standalone: served by `highorder --assets`
 *   vite build --mode simulator     + the dev chrome (lazy chunk) and recordings
 *   vite build --mode embed         a library: one script that registers the
 *                                   element, plus the theme stylesheet
 *
 * Nothing else changes between them — the modes differ in what is included and
 * how the result is packaged, not in what the client is.
 */
export default defineConfig(({ mode }) => {
  const plugins = [react(), tailwindcss()]

  if (mode === 'embed') {
    return {
      plugins,
      // `src/embed.jsx` registers the element and attaches the renderer; the
      // theme pack's CSS is extracted next to it as highorder-theme.css.
      build: {
        outDir: 'dist-embed',
        emptyOutDir: true,
        lib: {
          entry: 'src/embed.jsx',
          name: 'HighOrderEmbed',
          formats: ['iife'],
          fileName: () => 'highorder-app.js',
          cssFileName: 'highorder-theme',
        },
      },
      // An IIFE for a `<script>` tag has no bundler to do this substitution:
      // React would look for `process.env.NODE_ENV` at runtime and throw. Library
      // mode leaves that expression alone by design, so we fill it in here.
      define: {
        'process.env.NODE_ENV': JSON.stringify('production'),
        'import.meta.env.MODE': JSON.stringify(mode),
      },
    }
  }

  return {
    plugins,
    // Dev only: the app and the protocol on one origin in production, so the
    // proxy exists to imitate `highorder --assets`, nothing more.
    server: {
      port: 5173,
      proxy: { '/api': { target: 'http://127.0.0.1:6300', changeOrigin: false } },
    },
    build: {
      outDir: 'dist',
      emptyOutDir: true,
    },
  }
})
