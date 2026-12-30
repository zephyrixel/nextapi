import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api, type Schema } from '../../api/http'
import { endpoints } from '../../api/generated/endpoints'
import { Button } from '../../shared/ui/Button'
import { RequestStatus } from '../../shared/ui/RequestStatus'
import type { JobItem } from './types'

function download(item: JobItem, batch: boolean) {
  return endpoints.downloadImages.path.replace('{grant}', item.grant_id)
    .replace('{id}', batch ? item.batch_id : item.id).replace('{kind}', batch ? 'archive' : 'content')
}

export function JobItems({ items }: { items: JobItem[] }) {
  const { t, i18n } = useTranslation('jobs')
  const cache = useQueryClient()
  const change = useMutation({
    mutationFn: ({ id, grant, body }: { id: string; grant: string; body: Schema['ImageOperation'] }) =>
      api('changeImages', { path: { id, grant }, body }),
    onSettled: () => cache.invalidateQueries({ queryKey: ['listImages'] }),
  })
  const first = items[0]
  if (!first) return <p>{t('empty', { ns: 'app' })}</p>
  const pending = items.some(i => i.status === 'queued' || i.status === 'sending')
  const complete = items.some(i => i.status === 'completed')
  const act = (body: Schema['ImageOperation'], id = first.batch_id) => {
    if (body === 'cancel_batch' || window.confirm(t('confirmDelete'))) change.mutate({ id, grant: first.grant_id, body })
  }
  return <article className="panel grid min-w-0 gap-3 break-words">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <Link to={'/jobs/' + first.batch_id} className="font-medium text-action underline">{first.model} · #{first.batch_id}</Link>
      <div className="flex flex-wrap items-center gap-3">
        {items.some(i => i.status === 'queued') && <Button busy={change.isPending} intent="secondary" label={t('cancel')} onClick={() => act('cancel_batch')} />}
        {complete && !pending && <>
          <a className="text-action underline" href={download(first, true)} download={first.batch_id + '.zip'}>{t('archive')}</a>
          <Button intent="danger" disabled={change.isPending} label={t('clear')} onClick={() => act('delete_batch')} />
        </>}
      </div>
    </div>
    <RequestStatus state={change} />
    {items.map(item => <div key={item.id} className="flex flex-wrap items-center justify-between gap-2 border-t border-subtle pt-2">
      <p>#{item.id} · {t(item.status)} <span className="text-sm text-secondary">{t('expires')} {new Date(item.expires_at).toLocaleString(i18n.language)}</span></p>
      {item.status === 'completed' && <div className="flex items-center gap-3">
        <a className="text-action underline" href={download(item,false)} download>{t('download')}</a>
        <Button intent="secondary" disabled={change.isPending} label={t('remove')} onClick={() => act('delete_output',item.id)} />
      </div>}
    </div>)}
  </article>
}
