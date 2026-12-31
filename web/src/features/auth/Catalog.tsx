import { useState } from 'react'
import type { ColumnDef } from '@tanstack/react-table'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'
import type { Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { DataTable } from '@/shared/ui/DataTable'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { Capabilities } from './Capabilities'

type Price = Schema['PublicPrice'] & { id: string }
const rates = ['price', 'output', 'cached'] as const

function Comparison({ rows }: { rows: Price[] }) {
  const { t } = useTranslation('auth')
  return <section className="grid gap-3 border-t pt-4">
    <h3 className="font-semibold">{t('compare')} · {rows[0]?.dimension} / {rows[0]?.denominator}</h3>
    {rates.map(field => <div key={field} className="grid gap-2">
      <h4 className="text-sm text-muted-foreground">{t(field)}</h4>
      <dl className="grid gap-2 md:grid-cols-3">
        {rows.map(row => <div key={row.id} className="flex flex-wrap justify-between gap-2 rounded-control bg-muted p-3">
          <dt>{row.model} · {row.platform}</dt>
          <dd className="text-right tabular-nums">{row[field] ? row[field] + ' USD' : t('missing')}</dd>
        </div>)}
      </dl>
    </div>)}
  </section>
}

function Prices({ prices: published }: { prices: Schema['PublicPrice'][] }) {
  // The public projection has no group ID. Equal rates can still be distinct rows.
  const prices = published.map((row, index) => ({ ...row, id: JSON.stringify([row, index]) }))
  const { t } = useTranslation('auth')
  const [search, setSearch] = useState('')
  const [platform, setPlatform] = useState('')
  const [ids, setIds] = useState<string[]>([])
  const selected = prices.filter(row => ids.includes(row.id))
  const first = selected[0]
  const rows = prices.filter(row => (!platform || platform === row.platform)
    && row.model.toLocaleLowerCase().includes(search.trim().toLocaleLowerCase()))
  const columns: ColumnDef<Price>[] = [
    { id: 'compare', header: t('compare'), cell: ({ row: { original: item, id } }) => {
      const checked = ids.includes(id)
      const incompatible = first && (first.denominator !== item.denominator || first.dimension !== item.dimension)
      return <input type="checkbox" aria-label={[t('compare'), item.platform, item.model, item.dimension, item.denominator].join(' ')}
        aria-describedby="compare-hint" checked={checked} disabled={!checked && (!!incompatible || selected.length >= 3)}
        onChange={() => setIds(checked ? ids.filter(value => value !== id) : [...ids, id])} />
    } },
    { id: 'model', header: t('model'), cell: ({ row }) => <div className="max-w-60 py-2">
      <strong>{row.original.model}</strong><p className="text-muted-foreground">{row.original.platform}</p>
    </div> },
    { id: 'meter', header: t('meter'), cell: ({ row }) => <span>{row.original.dimension} / {row.original.denominator}</span> },
    ...rates.map((field): ColumnDef<Price> => ({
      id: field, header: () => <span className="block text-right">{t(field)}</span>,
      cell: ({ row }) => <span className="block text-right tabular-nums">{row.original[field] || t('missing')}</span>,
    })),
  ]
  return <section className="panel grid min-w-0 gap-4">
    <div className="grid gap-3 md:grid-cols-2">
      <Field label={t('search')} control={<Input type="search" value={search} onChange={e => setSearch(e.target.value)} />} />
      <Field label={t('platform')} control={<select className="control" value={platform} onChange={e => setPlatform(e.target.value)}>
        <option value="">{t('allPlatforms')}</option>
        {[...new Set(prices.map(row => row.platform))].map(name => <option key={name}>{name}</option>)}
      </select>} />
    </div>
    <p id="compare-hint" className="text-sm text-muted-foreground">{t('compareHint')}</p>
    <div className="min-w-0 [&_table]:min-w-[43rem]">
      <DataTable caption={t('publicPrices')} filtered={!!(search || platform)} columns={columns} rows={rows} getRowId={row => row.id}
        sort={[]} onSortChange={() => {}} state="ready" />
    </div>
    {!rows.length && (search || platform) && <Button label={t('resetFilters')} intent="secondary"
      onClick={() => { setSearch(''); setPlatform('') }} />}
    {first && <>
      <Comparison rows={selected} />
      <Button label={t('clearCompare')} intent="secondary" onClick={() => setIds([])} />
    </>}
  </section>
}

export function Catalog() {
  const { t } = useTranslation('auth')
  const { state } = useLocation()
  const site = useRead('publicContent', {})
  const [inspect, setInspect] = useState(!!state?.fromWorkspace)
  const session = useRead('currentUser', {}, inspect)
  return <>
    <h1 className="page-title">{t('models')}</h1>
    <RequestStatus state={site} />
    {site.isError && <Button intent="secondary" label={t('retry')} onClick={() => void site.refetch()} />}
    {site.isSuccess && <Prices prices={site.data.prices} />}
    <section className="panel grid gap-4">
      <h2 className="text-lg font-semibold">{t('capabilities')}</h2>
      {!inspect ? <div className="flex flex-wrap items-center gap-4">
        <Button label={t('inspect')} intent="secondary" onClick={() => setInspect(true)} />
        <Link to="/login">{t('signIn')}</Link>
      </div> : session.isSuccess ? <Capabilities key={session.data.id + '/' + session.data.authority_revision} />
        : <>
          <RequestStatus state={session} />
          {session.isError && <Link to="/login">{t('signIn')}</Link>}
        </>}
    </section>
  </>
}
