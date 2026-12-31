import { useInfiniteQuery } from '@tanstack/react-query'
import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link, useLocation, useSearchParams } from 'react-router'
import { api, HttpError } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { CallTable } from './CallTable'
import { Filters } from './Filters'
import { Failures } from './Failures'
import { callFilters, historyLink, type CallFilters } from './window'

function Calls({ filters }: { filters: CallFilters }) {
  const { t, i18n } = useTranslation('usage')
  const { state } = useLocation()
  const filtered = Object.keys(filters).some(field => field !== 'limit')
  const calls = useInfiniteQuery({
    queryKey: ['listUsage', 'history', filters],
    initialPageParam: '',
    queryFn: ({ signal, pageParam }) => api('listUsage', {
      query: { ...filters, ...(pageParam && { cursor: pageParam }) },
    }, signal),
    getNextPageParam: page => page.next_cursor,
    gcTime: 120_000,
  })
  const denied = calls.error instanceof HttpError && calls.error.inaccessible
  const ready = calls.isSuccess || (calls.isFetchNextPageError && !denied)
  const page = ready ? calls.data?.pages[0] : undefined
  useEffect(() => {
    if (!state?.returnCall || !ready) return
    const target = document.getElementById('call-' + state.returnCall) ?? document.getElementById('history')
    target?.focus()
  }, [state, ready])
  return <>
    <Filters filters={filters} />
    <section className="panel grid min-w-0 gap-3">
      {page && <time className="text-sm text-muted-foreground" dateTime={page.as_of}>{t('asOf')} {formatInstant(page.as_of, i18n.language, 'UTC')}</time>}
      <RequestStatus state={calls} />
      {calls.isError && !ready &&
        <Button intent="secondary" label={t('retry')} onClick={() => void calls.refetch()} />}
      {page && <CallTable rows={calls.data?.pages.flatMap(item => item.items) ?? []}
        from={historyLink(filters)} filtered={filtered} refreshing={calls.isRefetching} />}
      {page?.items.length === 0 && !filtered && <Link to="/keys?create=1">{t('create')}</Link>}
      {page && calls.hasNextPage && <Button intent="secondary" busy={calls.isFetching}
        label={t(calls.isFetchNextPageError ? 'retry' : 'more')} onClick={() => void calls.fetchNextPage()} />}
    </section>
  </>
}

export function History() {
  const { t } = useTranslation('usage')
  const [params] = useSearchParams()
  const failures = params.get('view') === 'failures'
  const filters = callFilters(params)
  return <>
    <h1 id="history" tabIndex={-1} className="page-title">{t('usage')}</h1>
    <nav aria-label={t('usage')} className="flex flex-wrap gap-2">
      <Link className="nav-link" aria-current={!failures ? 'page' : undefined} to={historyLink(filters)}>{t('history')}</Link>
      <Link className="nav-link" aria-current={failures ? 'page' : undefined} to={historyLink(filters, true)}>{t('failures')}</Link>
    </nav>
    {failures ? <Failures /> : <Calls filters={filters} />}
  </>
}
