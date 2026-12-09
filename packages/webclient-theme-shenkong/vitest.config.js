/**
 * Plain object, no `vite` import: this package ships data and CSS, so its tests
 * need neither a DOM nor a bundler.
 */
export default {
  test: {
    environment: 'node',
    include: ['test/**/*.test.js'],
  },
}
