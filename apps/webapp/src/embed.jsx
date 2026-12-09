/**
 * The embed build: one script, one element.
 *
 * A host page needs nothing but this file and (for the fonts and the token
 * values) the stylesheet next to it:
 *
 *   <link rel="stylesheet" href="highorder-theme.css">
 *   <script src="highorder-app.js"></script>
 *   <highorder-app theme="jarvis"></highorder-app>
 *
 * Every `<highorder-app>` in the document gets the renderer automatically unless
 * it already has one, so declarative use needs no JavaScript of its own and a
 * page that wants to drive it (`configure`, `tree`) still can.
 */

import '@highorder/webclient-theme-shenkong/theme.css'

import { RENDER_SLOT, defineElement } from '@highorder/webclient-element'
import { createElementRenderer } from '@highorder/webclient-react'

defineElement()

function attach() {
  for (const element of document.querySelectorAll('highorder-app')) {
    if (!element[RENDER_SLOT]) {
      element[RENDER_SLOT] = createElementRenderer()
    }
  }
}

// Also for elements added later — this is a script tag, not a framework.
new MutationObserver(attach).observe(document.documentElement, {
  childList: true,
  subtree: true,
})

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', attach, { once: true })
} else {
  attach()
}
