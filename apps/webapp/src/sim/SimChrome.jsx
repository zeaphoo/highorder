/**
 * The simulator's chrome — dev only, lazy-loaded.
 *
 * It observes, it does not participate: the transport's call log and the events
 * the element emits (`highorder:change`, `highorder:action`) are the same things
 * a real host would listen to. Nothing here reaches into the client.
 */

import { useEffect, useState } from 'react'

import './sim.css'

const MAX = 8

export default function SimChrome({ source, transport, events }) {
  // The transport records into an array nobody notifies us about, so the chrome
  // samples it. A dev panel that only redrew on React state would miss exactly
  // the calls it exists to show.
  const [, setTick] = useState(0)
  useEffect(() => {
    const id = setInterval(() => setTick((tick) => tick + 1), 400)
    return () => clearInterval(id)
  }, [])

  const calls = transport?.calls ?? []

  return (
    <aside className="sim">
      <section>
        <h2>source</h2>
        <div className="sim__row">
          <span>transport</span>
          <span className="sim__badge">{source}</span>
        </div>
        <div className="sim__row">
          <span>url</span>
          <span>{transport?.url ?? 'same origin'}</span>
        </div>
      </section>

      <section data-sim="calls">
        <h2>calls ({calls.length})</h2>
        {calls.length === 0 ? (
          <p className="sim__empty">nothing sent yet</p>
        ) : (
          <ul className="sim__log">
            {calls
              .slice(-MAX)
              .reverse()
              .map((call, index) => (
                <li key={`${call.at}-${index}`}>
                  {call.operation} · {call.at % 100000}
                </li>
              ))}
          </ul>
        )}
      </section>

      <section data-sim="events">
        <h2>events ({events.length})</h2>
        {events.length === 0 ? (
          <p className="sim__empty">no events yet</p>
        ) : (
          <ul className="sim__log">
            {events
              .slice(-MAX)
              .reverse()
              .map((event, index) => (
                <li key={index}>
                  {event.type}
                  {event.detail ? ` ${JSON.stringify(event.detail)}` : ''}
                </li>
              ))}
          </ul>
        )}
      </section>
    </aside>
  )
}
