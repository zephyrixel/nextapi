import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Skeleton } from '@/shared/ui/primitives/skeleton'
import type { PaymentAction } from './types'

const CancelDialog = lazy(() => import('./CancelDialog'))
const QRCode = lazy(async () => ({ default: (await import('qrcode.react')).QRCodeSVG }))

export function Payment({ action, disabled, busy, pay }: {
  action: PaymentAction
  disabled: boolean
  busy: boolean
  pay: () => void
}) {
  const { t } = useTranslation('checkout')
  if (action.kind === 'qr_code') {
    return <figure className="grid justify-items-center gap-2">
      <figcaption className="text-center text-sm text-muted-foreground">{t('scanHelp')}</figcaption>
      <Suspense fallback={<Skeleton className="aspect-square w-full max-w-[clamp(11rem,30dvh,15rem)]" />}>
        <QRCode value={action.value} size={240} marginSize={4} title={t('scan')}
          className="h-auto w-full max-w-[clamp(11rem,30dvh,15rem)] rounded-control [color-scheme:light] [forced-color-adjust:none]" />
      </Suspense>
    </figure>
  }
  return <Button intent="primary" label={t('actions.' + action.kind)}
    busy={busy} disabled={disabled} onClick={pay} />
}

export function CancelPayment({ id, disabled, busy, cancel }: {
  id: string
  disabled: boolean
  busy: boolean
  cancel: () => void
}) {
  const { t } = useTranslation('checkout')
  const [trigger, setTrigger] = useState<HTMLButtonElement>()
  return <div className="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
    <p className="text-sm text-muted-foreground">{t('cancel.hint')}</p>
    <Button intent="secondary" className="text-destructive" label={t('cancel.open')} disabled={disabled} busy={busy}
      onClick={event => setTrigger(event.currentTarget)} />
    {trigger && <Suspense fallback={<span role="status">{t('app:loading')}</span>}>
      <CancelDialog id={id} disabled={disabled} cancel={cancel} close={() => setTrigger(undefined)} restoreFocus={() => trigger.focus()} />
    </Suspense>}
  </div>
}
