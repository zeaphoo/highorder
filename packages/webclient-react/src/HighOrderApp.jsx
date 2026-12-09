import { useCallback } from 'react'
import * as Dialog from '@radix-ui/react-dialog'

import { HighOrderProvider, useHighOrder } from './AppContext.jsx'
import { PortalHost, usePortalContainer } from './PortalHost.jsx'
import { Badge, Button, Panel, Separator, Spinner, StatusText } from './skin/index.jsx'

/**
 * The React client. Two ways to consume it:
 *   - as a component (apps/webapp, own pages)
 *   - through createElementRenderer() which mounts it inside the
 *     <highorder-app> custom element for third-party embedding
 */
export function HighOrderApp({ endpoint = '', locale = 'en', theme = 'light', design, onEvent }) {
  return (
    <HighOrderProvider endpoint={endpoint} locale={locale} onEvent={onEvent}>
      <div className="ho-app" data-theme={theme} data-design={design} data-testid="highorder-app">
        <PortalHost>
          <Shell />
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
      <p className="ho-muted ho:text-xs">{t('app.tagline')}</p>

      <StatusText label="endpoint" tone={snapshot.endpoint || app.endpoint ? tone : 'offline'}>
        <code>{app.endpoint || '—'}</code>
      </StatusText>

      {snapshot.status === 'connecting' ? <Spinner label={t('status.connecting')} /> : null}

      {snapshot.error ? (
        <p className="ho-error">{String(snapshot.error.message ?? snapshot.error)}</p>
      ) : null}

      <Separator />

      <div className="ho:flex ho:flex-wrap ho:items-center ho:gap-2">
        <Button variant="primary" onClick={connect}>
          {snapshot.status === 'error' ? t('action.retry') : t('action.connect')}
        </Button>
        <LocaleSwitch />
        <DialogDemo />
      </div>

      <p className="ho-muted ho:text-xs">{t('placeholder.note')}</p>
    </Panel>
  )
}

function LocaleSwitch() {
  const { app } = useHighOrder()

  return (
    <div className="ho:flex ho:gap-1">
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
          <Dialog.Description className="ho-muted ho:text-xs">{t('dialog.body')}</Dialog.Description>
          <Dialog.Close asChild>
            <Button size="sm" variant="primary" className="ho:self-start">
              {t('dialog.close')}
            </Button>
          </Dialog.Close>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
