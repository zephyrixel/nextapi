import { useInfiniteQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

export function AuditHistory() {
  const { t } = useTranslation('ops')
  const entries = useInfiniteQuery({
    queryKey: ['listAudit'],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam, signal }) => api('listAudit', { query: pageParam ? { before: pageParam } : {} }, signal),
    getNextPageParam: page => page.next_cursor,
    gcTime: 0,
  })
  return (
    <section className="panel grid min-w-0 content-start gap-4">
      <h2 className="text-lg font-semibold">{t('history')}</h2>
      {entries.isPending && <p role="status">{t('loading', { ns: 'app' })}</p>}
      {entries.isError && <Notice kind="danger" title={t('unavailable', { ns: 'app' })}
        action={<Button intent="secondary" label={t('refresh')} onClick={() => void entries.refetch()} />} />}
      {entries.isSuccess && <>
        {!entries.data.pages[0]?.items.length && <p>{t('empty', { ns: 'app' })}</p>}
        <ol className="divide-y divide-subtle">
          {entries.data.pages.flatMap(page => page.items).map(event => (
            <li key={event.id} className="grid min-w-0 gap-1 py-3 [overflow-wrap:anywhere]">
              <div className="flex flex-wrap justify-between gap-2">
                <strong>{event.action}</strong>
                <time className="text-sm text-secondary" dateTime={event.created_at}>{new Date(event.created_at).toLocaleString()}</time>
              </div>
              <p className="text-sm text-secondary">
                {t('event', { id: event.id, actor: event.actor ?? t('system'), subject: event.subject })}
              </p>
            </li>
          ))}
        </ol>
        {entries.hasNextPage && <Button intent="secondary" label={t('more')} busy={entries.isFetching}
          onClick={() => void entries.fetchNextPage()} />}
      </>}
    </section>
  )
}
