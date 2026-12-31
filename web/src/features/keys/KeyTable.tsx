import { useEffect, useState } from 'react'
import type { ColumnDef, SortingState } from '@tanstack/react-table'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link, useLocation } from 'react-router'
import type { Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { DataTable } from '@/shared/ui/DataTable'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { StatusText } from '@/shared/ui/StatusText'

type Key = Schema['KeyView']
const size = 20

export function KeyStatus({ item }: { item: Key }) {
  const { t } = useTranslation('keys')
  const expired = item.expires_at && Date.parse(item.expires_at) <= Date.now()
  if (!item.active) return <StatusText kind="info" label={t('inactive')} />
  return <StatusText kind={expired ? 'warning' : 'success'} label={t(expired ? 'expired' : 'active')} />
}

export function KeyTable({ rows, groups, refreshing }: {
  rows: Key[]; groups: Schema['Membership'][]; refreshing: boolean
}) {
  const { t, i18n } = useTranslation('keys')
  const { state } = useLocation()
  const [filter, setFilter] = useState<string>(state?.list?.filter ?? '')
  const [sort, setSort] = useState<SortingState>(state?.list?.sort ?? [])
  const [page, setPage] = useState<number>(state?.list?.page ?? 0)
  const names = new Map(groups.map(g => [g.id, g.name]))
  const groupNames = (row: Key) => row.group_ids.map(id => names.get(id) ?? '#' + id).join(', ')
  const search = filter.trim().toLocaleLowerCase()
  const matches = rows.filter(row => [row.label, row.id, groupNames(row)].some(text => text.toLocaleLowerCase().includes(search)))
  const first = sort[0]
  if (first) {
    const value = (row: Key) => first.id === 'label' ? row.label : groupNames(row)
    matches.sort((a, b) => value(a).localeCompare(value(b), i18n.language) * (first.desc ? -1 : 1))
  }
  const offset = Math.max(0, Math.min(page, Math.ceil(matches.length / size) - 1)) * size
  useEffect(() => {
    if (state?.row) (document.getElementById('key-' + state.row) ?? document.getElementById('keys'))?.focus()
  }, [state])
  const columns: ColumnDef<Key>[] = [
    { accessorKey: 'label', header: t('label'), cell: ({ row: { original: item } }) => (
      <Link id={'key-' + item.id} className="inline-grid min-h-row max-w-52 content-center py-1"
        state={{ list: { filter, sort, page } }} to={'/keys/' + encodeURIComponent(item.id)}>
        {item.label}<span className="font-mono text-xs text-muted-foreground">#{item.id}</span>
      </Link>
    ) },
    { id: 'group', accessorFn: groupNames, header: t('group') },
    { id: 'status', header: t('status'), cell: ({ row }) => <KeyStatus item={row.original} /> },
    { id: 'quota', header: () => <span className="block text-right">{t('limit')}</span>, cell: ({ row: { original } }) =>
      <span className="block text-right tabular-nums">{original.quota ? original.quota.amount + ' ' + original.quota.currency : t('unlimited')}</span> },
    { id: 'expires', header: t('expires'), cell: ({ row: { original } }) => original.expires_at
      ? <time dateTime={original.expires_at}>{formatInstant(original.expires_at, i18n.language, 'UTC')}</time> : t('never') },
  ]
  return <section className="panel grid min-w-0 gap-3">
    <div className="max-w-lg">
      <Field label={t('filter')} control={<Input type="search" value={filter}
        onChange={e => { setFilter(e.target.value); setPage(0) }} />} />
    </div>
    <div className="min-w-0 [&_table]:min-w-[38rem]">
      <DataTable filtered={!!search} caption={t('results', { count: matches.length })} columns={columns}
        rows={matches.slice(offset, offset + size)} getRowId={item => item.id} sort={sort}
        onSortChange={next => { setSort(next); setPage(0) }} state={refreshing ? 'refreshing' : 'ready'} />
    </div>
    {!refreshing && !matches.length && (search
      ? <Button intent="secondary" label={t('reset')} onClick={() => setFilter('')} />
      : <Link className="justify-self-center" to="/keys?create=1">{t('firstKey')}</Link>)}
    {matches.length > size && <nav className="flex flex-wrap items-center justify-end gap-3" aria-label={t('title')}>
      <span role="status" className="text-sm tabular-nums">{offset + 1}–{Math.min(offset + size, matches.length)}</span>
      <Button intent="secondary" label={t('prev')} disabled={!offset} onClick={() => setPage(offset / size - 1)} />
      <Button intent="secondary" label={t('next')} disabled={offset + size >= matches.length} onClick={() => setPage(offset / size + 1)} />
    </nav>}
  </section>
}
