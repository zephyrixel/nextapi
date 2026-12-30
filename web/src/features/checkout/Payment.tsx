import { lazy, Suspense } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Skeleton } from '@/shared/ui/primitives/skeleton'
import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription,
  AlertDialogFooter, AlertDialogHeader, AlertDialogTitle, AlertDialogTrigger,
} from '@/shared/ui/primitives/alert-dialog'
import type { PaymentAction } from './types'

const QRCode = lazy(async () => ({ default: (await import('qrcode.react')).QRCodeSVG }))

export function Payment({ action, disabled, busy, pay }: {
  action: PaymentAction
  disabled: boolean
  busy: boolean
  pay: () => void
}) {
  const { t } = useTranslation('checkout')
  if (action.kind === 'qr_code') {
    return <figure className="grid justify-items-center gap-3">
      <Suspense fallback={<Skeleton className="aspect-square w-full max-w-60" />}>
        <QRCode value={action.value} size={240} marginSize={4} title={t('scan')}
          className="h-auto w-full max-w-60 rounded-control [color-scheme:light] [forced-color-adjust:none]" />
      </Suspense>
      <figcaption className="text-center text-sm text-muted-foreground">{t('scanHelp')}</figcaption>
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
  return <div className="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
    <p className="text-sm text-muted-foreground">{t('cancel.hint')}</p>
    <AlertDialog>
      <AlertDialogTrigger asChild>
        <Button intent="secondary" className="text-destructive" label={t('cancel.open')} disabled={disabled} busy={busy} />
      </AlertDialogTrigger>
      <AlertDialogContent className="max-h-[90dvh] w-[calc(100%-2rem)] overflow-y-auto">
        <AlertDialogHeader>
          <AlertDialogTitle>{t('cancel.title', { id })}</AlertDialogTitle>
          <AlertDialogDescription>{t('cancel.description')}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel className="min-h-touch">{t('cancel.keep')}</AlertDialogCancel>
          <AlertDialogAction variant="destructive" className="min-h-touch" disabled={disabled} onClick={cancel}>
            {t('cancel.confirm')}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  </div>
}
