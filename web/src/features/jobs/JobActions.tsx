import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { endpoints } from '@/api/generated/endpoints'
import { request, type Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import {
  AlertDialog, AlertDialogTrigger, AlertDialogContent, AlertDialogHeader, AlertDialogTitle,
  AlertDialogDescription, AlertDialogFooter, AlertDialogCancel, AlertDialogAction,
} from '@/shared/ui/primitives/alert-dialog'
import type { JobItem } from './types'

export function Download({ item, archive = false }: { item: JobItem; archive?: boolean }) {
  const { t } = useTranslation('jobs')
  const id = archive ? item.batch_id : item.id
  const href = endpoints.downloadImages.path.replace('{grant}', encodeURIComponent(item.grant_id))
    .replace('{id}', encodeURIComponent(id)).replace('{kind}', archive ? 'archive' : 'content')
  const label = t(archive ? 'archive' : 'download')
  return <a aria-label={label + ' #' + id} href={href} download={archive ? id + '.zip' : true}>{label}</a>
}

type Action = Schema['ImageOperation']
const labels: Record<Action, string> = { cancel_batch: 'cancel', delete_batch: 'clear', delete_output: 'remove' }

export function ConfirmChange({ item, action, disabled }: { item: JobItem; action: Action; disabled: boolean }) {
  const { t } = useTranslation('jobs')
  const cache = useQueryClient()
  const id = action === 'delete_output' ? item.id : item.batch_id
  const label = t(labels[action])
  const command = useMutation({
    retry: false,
    mutationFn: () => request('changeImages', { path: { id, grant: item.grant_id }, body: action }),
    onSettled: () => cache.invalidateQueries({ queryKey: ['listImages'] }),
  })
  return <div className="grid justify-items-start gap-1">
    <AlertDialog>
      <AlertDialogTrigger asChild>
        <Button label={label} aria-label={label + ' #' + id} intent={action === 'cancel_batch' ? 'secondary' : 'danger'}
          busy={command.isPending} disabled={disabled} />
      </AlertDialogTrigger>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{label} · #{id}</AlertDialogTitle>
          <AlertDialogDescription>{t(action === 'cancel_batch' ? 'confirmCancel' : 'confirmDelete')}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t('keep')}</AlertDialogCancel>
          <AlertDialogAction variant="destructive" disabled={disabled || command.isPending}
            onClick={() => command.mutate()}>{label}</AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
    {command.isError || (command.data && command.data.kind !== 'success')
      ? <p role="alert" className="text-sm text-destructive">{t('changeError')}</p> : null}
  </div>
}
