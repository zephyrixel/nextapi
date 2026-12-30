import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import {
  AlertDialog, AlertDialogTrigger, AlertDialogContent, AlertDialogHeader, AlertDialogTitle,
  AlertDialogDescription, AlertDialogFooter, AlertDialogCancel, AlertDialogAction,
} from '@/shared/ui/primitives/alert-dialog'
import { useKeyCommand } from './queries'

export function Revoke({ item, tag, disabled }: { item: Schema['KeyView']; tag: string; disabled: boolean }) {
  const { t } = useTranslation('keys')
  const revoke = useKeyCommand(item.id)
  const result = revoke.data
  return <section className="grid justify-items-start gap-3 border-t pt-4">
    <h2 className="text-lg font-semibold">{t('revoke')}</h2>
    <p className="text-sm text-muted-foreground">{t('effect')}</p>
    {result?.status === 'unknown' ? <Notice kind="warning" title={t('unknown')} action={
      <Button intent="secondary" label={t('check')} onClick={() => revoke.mutate({ action: result.action, check: result.operation })} />
    } /> : <AlertDialog key={tag}>
      <AlertDialogTrigger asChild>
        <Button intent="danger" busy={revoke.isPending} disabled={disabled} label={t('revoke')} />
      </AlertDialogTrigger>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{t('confirm', { name: item.label })}</AlertDialogTitle>
          <AlertDialogDescription>{t('effect')}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t('cancel')}</AlertDialogCancel>
          <AlertDialogAction variant="destructive" disabled={disabled} onClick={() => revoke.mutate({ action: 'revoke_key', id: item.id, tag })}>
            {t('revoke')}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>}
    {(revoke.isError || result?.status === 'rejected') && <Notice kind="danger" title={t('failed')} />}
  </section>
}
