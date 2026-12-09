/**
 * The recording the simulator plays back.
 *
 * A fixture is a transport, not a mock of the client: `createElementRenderer({
 * transport })` accepts it exactly where the HTTP transport goes, so nothing in
 * the client knows it is being recorded. Add an operation here and the
 * simulator can answer it; leave one out and it fails loudly.
 *
 * The delay is deliberate: "connecting…" is a state worth looking at, and a
 * fixture that answers instantly would never show it.
 */

import { createFixtureTransport } from '@highorder/webclient-core'

export const fixtureTransport = createFixtureTransport({
  delayMs: 600,
  responses: {
    hello: {
      app: 'highorder',
      version: 1,
      program: 'fixtures/dashboard.hola',
      capabilities: ['page', 'event'],
    },
  },
})
