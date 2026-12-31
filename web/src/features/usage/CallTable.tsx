import type { ColumnDef } from '@tanstack/react-table'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link, useLocation, useParams } from 'react-router'
import type { Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { DataTable } from '@/shared/ui/DataTable'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { StatusText, type StatusKind } from '@/shared/ui/StatusText'
import { callFilters, historyLink } from './window'

type Call = Schema['CallView']
const colors: Record<Call['billing_status'], StatusKind> = {
  settled: 'success', held: 'warning', released: 'info', review: 'warning', handed_off: 'info',
  unreserved: 'info', unknown: 'warning',
}

function Billing({ status }: { status: Call['billing_status'] }) {
  const { t } = useTranslation('usage')
  return <StatusText kind={colors[status] ?? 'warning'} label={t('billing.' + status, { defaultValue: t('unknown') })} />
}

function Charge({ call }: { call: Call }) {
  const { t } = useTranslation('usage')
  return <span className="block text-right tabular-nums">
    {call.amount == null ? t('unknown') : call.amount + ' ' + call.currency}
  </span>
}

export function CallTable({ rows, from, refreshing, filtered = false }: { rows: Call[]; from: string; refreshing: boolean; filtered?: boolean }) {
  const { t, i18n } = useTranslation('usage')
  const columns: ColumnDef<Call>[] = [
    { id: 'time', header: t('time'), cell: ({ row: { original: call } }) => (
      <Link className="inline-grid min-h-row content-center py-1" id={'call-' + call.id}
        to={'/calls/' + encodeURIComponent(call.id)} state={{ from }}>
        <time dateTime={call.created_at}>{formatInstant(call.created_at, i18n.language, 'UTC')}</time>
        <span className="font-mono text-xs text-muted-foreground">#{call.id}</span>
      </Link>
    ) },
    { id: 'model', header: t('model'), cell: ({ row }) => <span className="block max-w-64">{row.original.model}</span> },
    { id: 'delivery', header: t('delivery'), cell: ({ row }) => t('deliveries.' + row.original.delivery, { defaultValue: t('unknown') }) },
    { id: 'billing', header: t('settlement'), cell: ({ row }) => <Billing status={row.original.billing_status} /> },
    { id: 'amount', header: () => <span className="block text-right">{t('amount')}</span>, cell: ({ row }) => <Charge call={row.original} /> },
  ]
  return <div className="min-w-0 [&_table]:min-w-[39rem]">
    <DataTable filtered={filtered} caption={t('history')} columns={columns} rows={rows} getRowId={row => row.id}
      sort={[]} onSortChange={() => {}} state={refreshing ? 'refreshing' : 'ready'} />
  </div>
}

export function CallDetails() {
  const { t, i18n } = useTranslation('usage')
  const { id = '' } = useParams()
  const { state } = useLocation()
  const from = typeof state?.from === 'string' ? state.from : ''
  const search = new URLSearchParams(from.split('?')[1])
  const back = from === '/dashboard' ? from : historyLink(callFilters(search), search.get('view') === 'failures')
  const query = useRead('getCall', { path: { id } })
  const call = query.isSuccess && query.data.id === id ? query.data : undefined
  return <section className="panel mx-auto grid max-w-2xl gap-4">
    <h1 className="page-title">{t('details')}</h1>
    <RequestStatus state={query} />
    {query.isError && <Button intent="secondary" label={t('retry')} onClick={() => void query.refetch()} />}
    {call && <>
      <p className="font-mono">#{call.id}</p>
      <dl className="grid grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-3 [&_dd]:text-right">
        <dt>{t('time')}</dt><dd><time dateTime={call.created_at}>{formatInstant(call.created_at, i18n.language, 'UTC')}</time></dd>
        <dt>{t('model')}</dt><dd>{call.model}</dd>
        <dt>{t('delivery')}</dt><dd>{t('deliveries.' + call.delivery, { defaultValue: t('unknown') })}</dd>
        <dt>{t('settlement')}</dt><dd><Billing status={call.billing_status} /></dd>
        <dt>{t('amount')}</dt><dd><Charge call={call} /></dd>
        {call.service_tier && <><dt>{t('tier')}</dt><dd>{call.service_tier}</dd></>}
        {call.cached_input_tokens != null && <><dt>{t('cached')}</dt><dd>{call.cached_input_tokens}</dd></>}
      </dl>
      <h2 className="border-t pt-4 text-lg font-semibold">{t('units')}</h2>
      {call.units?.length ? <dl>{call.units.map(unit => <div key={unit.dimension + '/' + unit.unit}
        className="flex min-h-row flex-wrap justify-between gap-2">
        <dt>{unit.dimension}</dt><dd className="tabular-nums">{unit.value} {unit.unit}</dd>
      </div>)}</dl> : <p>{t('unknown')}</p>}
    </>}
    <Link to={back} replace state={{ returnCall: id }}>{t(back === '/dashboard' ? 'back' : 'history')}</Link>
  </section>
}
