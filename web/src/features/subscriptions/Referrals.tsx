import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import type { Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { DataTable } from '@/shared/ui/DataTable'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Amount, Instant, Pager, ReadStatus } from './Details'
import { useBenefits, useCursor } from './queries'

function ReferralSummary({ summary }: { summary: Schema['Affiliate'] }) {
  const { t } = useTranslation('subscriptions')
  return <section className="panel grid min-w-0 gap-4">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h2 className="text-lg font-semibold">{t('ref.summary')}</h2>
      {summary.code && <p>{t('ref.code')} <code className="select-all">{summary.code}</code></p>}
    </div>
    <dl className="grid min-w-0 gap-4 sm:grid-cols-2 lg:grid-cols-4 [&_dt]:text-sm [&_dt]:text-muted-foreground [&_dd]:mt-1 [&_dd]:text-xl [&_dd]:font-semibold">
      <div><dt>{t('ref.invited')}</dt><dd className="tabular-nums">{summary.invited}</dd></div>
      <div><dt>{t('ref.earnings')}</dt><dd><Amount amount={summary.earnings} /></dd></div>
      <div><dt>{t('ref.frozen')}</dt><dd><Amount amount={summary.frozen} /></dd></div>
      <div><dt>{t('ref.available')}</dt><dd><Amount amount={summary.available} /></dd></div>
    </dl>
    <p className="text-sm text-muted-foreground">{t('ref.rules', {
      rate: summary.basis_points / 100, hours: summary.freeze_hours,
    })}</p>
    <p className="border-t pt-3 text-sm">{t('ref.readOnly')}</p>
  </section>
}

function Earnings({ history }: { history: Schema['Earning'][] }) {
  const { t } = useTranslation('subscriptions')
  const [search, setSearch] = useState('')
  const query = search.trim().toLowerCase()
  function label(kind: string) {
    return ['reward', 'refund', 'wallet', 'offline'].includes(kind) ? t('ref.kind.' + kind) : kind
  }
  // The handler only consumes the cursor. Never advertise a search of the whole account.
  const rows = history.filter(row =>
    [row.id, row.amount, label(row.kind)].some(value => value.toLowerCase().includes(query)))

  return <section className="grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('ref.history')}</h2>
    <div className="flex flex-wrap items-end gap-2">
      <Field label={t('ref.search')} control={<Input type="search" className="min-h-touch"
        autoComplete="off" value={search} onChange={event => setSearch(event.target.value)} />} />
      {search && <Button intent="secondary" label={t('ref.clear')} onClick={() => setSearch('')} />}
    </div>
    {!rows.length ? <p role="status">{t(query ? 'ref.noMatch' : 'ref.empty')}</p> :
      <DataTable rows={rows} caption={t('ref.results', { total: rows.length })}
        getRowId={row => row.id} state="ready" sort={[]} onSortChange={() => {}}
        columns={[
          { id: 'kind', header: t('ref.type'), cell: ({ row }) => <div className="grid gap-1 py-2">
            {label(row.original.kind)}
            <code className="text-xs text-muted-foreground">#{row.original.id}</code>
          </div> },
          { id: 'amount', header: () => <div className="text-right">{t('ref.amount')}</div>,
            cell: ({ row }) => <div className="text-right"><Amount amount={row.original.amount} /></div> },
          { id: 'created', header: t('ref.date'), cell: ({ row }) => <div className="grid gap-1 py-2">
            <Instant value={row.original.created_at} />
            <span className="text-xs leading-[1.125rem] text-muted-foreground">
              {t('ref.availableAt')} <Instant value={row.original.available_at} />
            </span>
          </div> },
        ]} />}
  </section>
}

export function Referrals() {
  const { t } = useTranslation('subscriptions')
  const cursor = useCursor()
  const { data, status } = useBenefits('myReferrals', { query: cursor.query })
  // This endpoint returns at most 50 entries, in descending ID order, without next_cursor.
  const next = data?.history.length === 50 ? data.history.at(-1)?.id : undefined
  return <section className="grid min-w-0 gap-4">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div className="grid gap-1">
        <h1 ref={cursor.heading} tabIndex={-1} className="page-title">{t('ref.title')}</h1>
        <ReadStatus status={status} />
      </div>
      <Link to="/wallet">{t('wallet')}</Link>
    </header>
    {data && <>
      <ReferralSummary summary={data.summary} />
      <Earnings key={cursor.page} history={data.history} />
    </>}
    <Pager cursor={cursor} next={next} />
  </section>
}
