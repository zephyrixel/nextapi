import { Failures } from './Failures'
import { useQuery, useInfiniteQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'
import { Bulletins } from './Bulletins'
import { Inbox } from './Inbox'
import { Summary } from './Summary'

function CallRow({ call }: { call: Schema['CallView'] }) {
  const { i18n } = useTranslation('usage')
  return <Link className="flex flex-wrap items-center justify-between gap-2 border-t border-subtle py-3 hover:underline"
    to={'/calls/' + call.id}>
    <span className="min-w-0 break-all">{call.model} · #{call.id}</span>
    <time className="text-sm text-secondary">{new Date(call.created_at).toLocaleString(i18n.language)}</time>
    <span className="tabular-nums">{call.amount === null ? call.billing_status : call.amount + ' ' + call.currency}</span>
  </Link>
}

function History() {
  const { t } = useTranslation('usage')
  const calls = useInfiniteQuery({
    queryKey: ['listUsage'],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ signal, pageParam }) => api('listUsage', { query: { limit: 20, ...(pageParam && { cursor: pageParam }) } }, signal),
    getNextPageParam: page => page.next_cursor,
    gcTime: 0,
  })
  return <section className="panel grid gap-3">
    <h2 className="text-lg font-semibold">{t('history')}</h2>
    {calls.isError && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
    {calls.data?.pages.flatMap(page => page.items.map(call => <CallRow call={call} key={call.id} />))}
    {calls.data?.pages[0]?.items.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
    {calls.hasNextPage && <Button intent="secondary" busy={calls.isFetching} label={t('more')}
      onClick={() => void calls.fetchNextPage()} />}
  </section>
}

export function UsageOverview() {
  const { t } = useTranslation('usage')
  const workspace = useQuery({ queryKey: ['getWorkspace'], queryFn: ({ signal }) => api('getWorkspace', {}, signal), gcTime: 0 })
  const wallet = useQuery({ queryKey: ['getWallet'], queryFn: ({ signal }) => api('getWallet', {}, signal), gcTime: 0 })
  if (workspace.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (!workspace.data) return <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />
  return <div className="grid min-w-0 gap-5">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <h1 className="page-title">{t('title')}</h1>
      <nav className="flex flex-wrap gap-4 text-action underline">
        <Link to="/wallet">{t('wallet')}</Link>
        <Link to="/models">{t('models')}</Link>
        <Link to="/chat">{t('chat')}</Link>
        <Link to="/jobs">{t('jobs')}</Link>
        <Link to="/keys">{t('keys')}</Link><Link to="/purchase">{t('purchase')}</Link>
        <Link to="/redeem">{t('redeem')}</Link><Link to="/auth/callback">{t('back')}</Link>
      </nav>
    </header>
    <div className="grid min-w-0 items-start gap-5 lg:grid-cols-[2fr_1fr]">
      <Summary usage={workspace.data.usage} time={workspace.data.as_of} />
      <aside className="grid min-w-0 gap-5">
        <section className="panel grid gap-2">
          <h2 className="text-lg font-semibold">{t('wallet')}</h2>
          {wallet.data && <>
            <strong className="break-all text-2xl tabular-nums">{wallet.data.available} {wallet.data.currency}</strong>
            <span className="break-all text-sm text-secondary">{t('held')} · {wallet.data.held}</span>
          </>}
          {wallet.isError && <p role="alert">{t('unavailable', { ns: 'app' })}</p>}
        </section>
        <section className="panel grid gap-3">
          <h2 className="text-lg font-semibold">{t('groups')}</h2>
          {!workspace.data.groups.length && <p>{t('empty', { ns: 'app' })}</p>}
          {workspace.data.groups.map(group => <div key={group.id} className="grid gap-1 break-all">
            <strong>{group.name}</strong>
            <p className="text-sm text-secondary">{group.platform} · {group.rpm || '∞'} RPM · ×{group.price_factor}</p>
          </div>)}
        </section>
        <Bulletins />
      <Inbox />
      </aside>
    </div>
    <Failures />
    <History />
  </div>
}

export function CallDetails() {
  const { id = '' } = useParams()
  const { t } = useTranslation('usage')
  const query = useQuery({ queryKey: ['getCall', id], queryFn: ({ signal }) => api('getCall', { path: { id } }, signal), gcTime: 0 })
  const call = query.data
  if (!call) return <p role="status">{t(query.isPending ? 'loading' : 'unavailable', { ns: 'app' })}</p>
  return <section className="panel mx-auto grid max-w-lg gap-3">
    <h1 className="page-title">{t('history')}</h1>
    <CallRow call={call} />
    <p>{call.billing_status} · {call.delivery}</p>
    {call.units?.map(row => <p key={row.dimension}>{row.dimension} · {row.value}</p>)}
    <Link className="text-action underline" to="/dashboard">{t('back')}</Link>
  </section>
}

export { ChatWorkspace } from './ChatWorkspace'
