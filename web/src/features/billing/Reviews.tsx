import { useState } from 'react'
import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Clock, PageHeader, ReadState, Records, useCollection } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function ReviewQueue() {
  const { t } = useTranslation('billing')
  const location = useLocation()
  const focusId = typeof location.state?.focus === 'string' ? location.state.focus : undefined
  const [search, setSearch] = useState<string>(() => typeof location.state?.filter === 'string' ? location.state.filter : '')
  const focus = search === location.state?.filter ? focusId : undefined
  const list = useCollection('listReviews', focus ? 'all' : search ? 'search' : 'browse')
  const rows = list.data?.items.filter(row => [row.call_id, row.reason, row.status].join(' ').toLowerCase().includes(search.trim().toLowerCase()))
  return <>
    <PageHeader title={t('reviews')} description={list.data && <Clock value={list.data.as_of} />} />
    <ReadState query={list} />
    {rows && <>
      <Field label={t('reviewSearch')} control={<Input className="max-w-lg" type="search" value={search} onChange={e => setSearch(e.target.value)} />} />
      <Records more={list} focusId={focus} key={search} caption={t('reviewQueue')} rows={rows} getRowId={r => r.id} pageSize={20}
        sortBy={{ created: r => r.created_at }} columns={[
          { header: t('call'), cell: ({ row: { original: r } }) => <Link data-focus-id={r.id} className="inline-flex min-h-row items-center font-mono"
            state={{ origin: location.pathname, filter: search, focus: r.id }} to={`/admin/calls/${encodeURIComponent(r.call_id)}`}>#{r.call_id}</Link> },
          { header: t('status'), accessorKey: 'status' }, { header: t('reason'), accessorKey: 'reason' },
          { header: t('units'), accessorFn: r => r.confirmed_units ?? '—' },
          { id: 'created', header: t('created'), accessorKey: 'created_at', cell: ({ row }) => <Clock value={row.original.created_at} /> },
        ]} />
    </>}
  </>
}
