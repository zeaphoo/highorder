import { useCallback } from 'react'
import { applyEffects, eventForAction, formValues } from '@highorder/webclient-core'
import * as Dialog from '@radix-ui/react-dialog'

import { HighOrderProvider, useHighOrder } from './AppContext.jsx'
import { PortalHost, usePortalContainer } from './PortalHost.jsx'
import { RenderTree } from './render/RenderTree.jsx'
import { Badge, Button, Panel, Separator, Spinner, StatusText } from './skin/index.jsx'

/**
 * The React client. Two ways to consume it:
 *   - as a component (apps/webapp, own pages)
 *   - through createElementRenderer() which mounts it inside the
 *     <highorder-app> custom element for third-party embedding
 *
 * Either way the look comes from the `--ho-*` contract (see ../style.css), which
 * a theme pack fills in; the client itself has only a light and a dark palette.
 */
/**
 * `tree` is a core render-protocol node: when one is given, the client draws it
 * instead of its own shell — that is the path a server-described page takes.
 * `onAction(type, props)` is how the tree talks back; without it the objects
 * render, but nothing happens when they are used.
 */
export function HighOrderApp({
  endpoint = '',
  locale = 'en',
  theme = 'light',
  design,
  tree = null,
  // Injected by whoever mounts the client: the simulator plays fixtures back
  // through the same seam the browser uses for HTTP.
  transport,
  storage,
  onEvent,
  onAction,
  page = null,
  pageClient = null,
  onPage,
  onNavigate,
  onRefresh,
  onAlert,
  onOpenModal,
  onCloseModal,
}) {
  const currentPage = page ?? pageClient?.current ?? null
  const draw = currentPage?.tree ?? tree

  const handleAction = useCallback(
    async (type, props) => {
      if (!pageClient || !currentPage) {
        onAction?.(type, props)
        return
      }

      try {
        const next = await pageClient.event({
          name: props?.name,
          event: eventForAction(type),
          values: formValues(currentPage.tree),
          meta: props?.meta ?? {},
        })
        onPage?.(next)
        await applyEffects(next, {
          navigate: async (route) => {
            if (onNavigate) await onNavigate(route)
            else if (typeof window !== 'undefined') window.location.assign(route)
          },
          refresh: async () => {
            if (onRefresh) await onRefresh()
            else {
              const page = await pageClient.load(next.url)
              onPage?.(page)
            }
          },
          alert: (effect) => {
            if (onAlert) onAlert(effect)
            else if (typeof globalThis.alert === 'function') globalThis.alert(effect.text ?? '')
          },
          openModal: (name, modalTree, effect) => {
            onOpenModal ? onOpenModal(name, modalTree, effect) : onEvent?.('modal', effect)
          },
          closeModal: (name, effect) => {
            onCloseModal ? onCloseModal(name, effect) : onEvent?.('modal', effect)
          },
        })
      } catch (error) {
        onEvent?.('error', { error, type, props })
      }
    },
    [
      currentPage,
      onAction,
      onAlert,
      onCloseModal,
      onEvent,
      onNavigate,
      onOpenModal,
      onPage,
      onRefresh,
      pageClient,
    ],
  )
  return (
    <HighOrderProvider endpoint={endpoint} locale={locale} transport={transport} storage={storage} onEvent={onEvent}>
      <div className="ho-app" data-theme={theme} data-design={design} data-testid="highorder-app">
        <PortalHost>
          {draw ? <RenderTree node={draw} onAction={handleAction} /> : <Shell />}
        </PortalHost>
      </div>
    </HighOrderProvider>
  )
}

/** The machine's states, as the badge/status tones they read as. */
const TONES = {
  idle: 'offline',
  connecting: 'scanning',
  ready: 'active',
  error: 'critical',
}

function Shell() {
  const { app, snapshot } = useHighOrder()
  const t = app.t
  const tone = TONES[snapshot.status] ?? 'idle'

  const connect = useCallback(() => {
    app.connect().catch(() => {
      // the failure is already reflected in the state snapshot
    })
  }, [app])

  return (
    <Panel
      notch
      title={t('app.title')}
      actions={<Badge tone={tone}>{t(`status.${snapshot.status}`)}</Badge>}
    >
      <p className="ho-note">{t('app.tagline')}</p>

      <StatusText label="endpoint" tone={snapshot.endpoint || app.endpoint ? tone : 'offline'}>
        <code>{app.endpoint || '—'}</code>
      </StatusText>

      {snapshot.status === 'connecting' ? <Spinner label={t('status.connecting')} /> : null}

      {snapshot.error ? (
        <p className="ho-error">{String(snapshot.error.message ?? snapshot.error)}</p>
      ) : null}

      <Separator />

      <div className="ho-row">
        <Button variant="primary" onClick={connect}>
          {snapshot.status === 'error' ? t('action.retry') : t('action.connect')}
        </Button>
        <LocaleSwitch />
        <DialogDemo />
      </div>

      <p className="ho-note">{t('placeholder.note')}</p>
    </Panel>
  )
}

function LocaleSwitch() {
  const { app } = useHighOrder()

  return (
    <div className="ho-row">
      {app.i18n.locales.map((code) => (
        <Button
          key={code}
          size="sm"
          variant={code === app.i18n.locale ? 'primary' : 'ghost'}
          onClick={() => app.setLocale(code)}
        >
          {code}
        </Button>
      ))}
    </div>
  )
}

/** Shows the portal containment rule: the dialog stays inside our root. */
function DialogDemo() {
  const { app } = useHighOrder()
  const container = usePortalContainer()
  const t = app.t

  return (
    <Dialog.Root>
      <Dialog.Trigger asChild>
        <Button size="sm">{t('dialog.open')}</Button>
      </Dialog.Trigger>
      <Dialog.Portal container={container}>
        <Dialog.Overlay className="ho-overlay" />
        <Dialog.Content className="ho-dialog">
          <Dialog.Title className="ho-dialog__title">{t('dialog.title')}</Dialog.Title>
          <Dialog.Description className="ho-note">{t('dialog.body')}</Dialog.Description>
          <Dialog.Close asChild>
            <Button size="sm" variant="primary" className="ho-self-start">
              {t('dialog.close')}
            </Button>
          </Dialog.Close>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
