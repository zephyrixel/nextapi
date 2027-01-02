import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'
import { ListDetail, PageHeader, ReadState, Records, Section, useCollection } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Members } from './Members'

const CreateGroup = lazy(() => import('./CreateGroup'))
const Channel = lazy(() => import('./Channel'))

export function GroupList() {
  const { t } = useTranslation('routing')
  const [creating, setCreating] = useState(false)
  const [params, setParams] = useSearchParams()
  const [search, setSearch] = useState('')
  const groups = useCollection('listGroups', search || params.has('group') ? 'search' : 'browse')
  const rows = groups.data?.items.filter(g => [g.name, g.platform, ...g.models].join(' ').toLowerCase().includes(search.trim().toLowerCase()))
  const group = rows?.find(g => g.id === params.get('group'))
  return <>
    <PageHeader description={t('scope')} action={<Dialog title={t('create')} description={t('groupHint')} open={creating} onOpenChange={setCreating}
      trigger={<Button intent="primary" label={t('create')} />}>
      {creating && <Suspense fallback={t('app:loading')}><CreateGroup created={id => {
        setCreating(false); setSearch(''); setParams({ group: id })
      }} /></Suspense>}
    </Dialog>} />
    <ReadState query={groups} />
    {rows && <>
      <Field label={t('search')} control={<Input type="search" className="max-w-lg" value={search} onChange={e => setSearch(e.target.value)} />} />
      <ListDetail title={group?.name ?? t('group')} onClose={() => setParams({}, { replace: true })} list={<>
        <Records more={groups} key={search} caption={t('scope')} rows={rows} getRowId={g => g.id} pageSize={20}
          sortBy={{ name: g => g.name, platform: g => g.platform }} columns={[
            { id: 'name', header: t('name'), accessorKey: 'name', cell: ({ row: { original: g } }) =>
              <button type="button" className="min-h-row text-left underline" aria-expanded={group?.id === g.id} onClick={() => setParams({ group: g.id })}>{g.name} · #{g.id}</button> },
            { id: 'platform', header: t('platform'), accessorKey: 'platform' },
            { header: t('modelCount'), accessorFn: g => g.models.length },
          ]} />
      </>}>
        {group && <Section key={group.id} title={group.name + ' · ' + group.platform} action={<Link to={`/admin/channels?group=${group.id}`}>{t('channels')}</Link>}>
          <ul className="flex flex-wrap gap-2">{group.models.map(model => <li key={model} className="rounded-control bg-muted px-2 py-1 text-sm">
            {model}{group.adapters?.[model] && ' → ' + group.adapters[model]}</li>)}</ul>
          <Members id={group.id} />
        </Section>}
      </ListDetail>
    </>}
  </>
}

export function ChannelList() {
  const { t } = useTranslation('routing')
  const groups = useCollection('listGroups')
  const [params, setParams] = useSearchParams()
  const group = groups.data?.items.find(g => g.id === params.get('group')) ?? groups.data?.items[0]
  return <>
    <PageHeader description={t('channelHint')} />
    <ReadState query={groups} />
    {groups.data && !group && <Link to="/admin/groups">{t('create')}</Link>}
    {group && <>
      <Field label={t('group')} control={<select className="control max-w-lg" value={group.id} onChange={e => setParams({ group: e.target.value })}>
        {groups.data?.items.map(g => <option key={g.id} value={g.id}>{g.name} · {g.platform}</option>)}
      </select>} />
      <Suspense fallback={t('app:loading')}><Channel key={group.id} group={group} /></Suspense>
    </>}
  </>
}
