/**
 * The client, as the application sees it.
 *
 * There is exactly one way in: the `<highorder-app>` element (see
 * `@highorder/webclient-element`) plus the renderer below. Components are not
 * exported — a second way to mount the client would mean a second way to
 * deliver its stylesheet, and the shadow root only lets us do that once.
 *
 * For a page, use the element with a `tree`; for the client's own shell, the
 * same element with no tree.
 */

export { createElementRenderer } from './ElementRenderer.jsx'
