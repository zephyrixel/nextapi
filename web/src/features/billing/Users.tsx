import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ListDetail, Clock, Command, Filters, LoadMore, PageHeader, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { ChangeMembers } from './ChangeMembers'

const UserDetails = lazy(() => import('./UserDetails'))

export function UserManagement() {
  const { t } = useTranslation('billing')
  const [filters, setFilters] = useState({ name: '', group: '' })
  const [before, setBefore] = useState('')
  const [creating, setCreating] = useState(false)
  const [selected, setSelected] = useState<ReadonlyMap<string, string>>(new Map())
  const [detail, setDetail] = useState('')
  const { name, group } = filters
  const users = useResource('searchUsers', { query: {
    ...name && { name }, ...group && { group_id: group }, ...before && { before },
  } })
  const current = users.data?.items.find(u => u.id === detail)
  function changePage(cursor: string) {
    setBefore(cursor)
    setDetail('')
    setSelected(new Map())
  }
  return <>
    <PageHeader description={users.data && <Clock value={users.data.as_of} />} action={
      <Dialog open={creating} onOpenChange={setCreating} title={t('createUser')} description={t('accountHint')}
        trigger={<Button intent="primary" label={t('createUser')} />}>
        {creating && <Command op="createMember" action="create_member" label={t('createUser')} invalidate={['searchUsers']}
          params={(data, header) => ({ header, body: { name: String(data.get('name')).trim(), password: String(data.get('password')) } })}
          onDone={() => { setCreating(false); changePage('') }}>
          <Field label={t('name')} control={<Input name="name" required maxLength={96} pattern="[a-zA-Z0-9._\-]+" autoComplete="off" />} />
          <Field label={t('initial')} control={<Input name="password" type="password" autoComplete="new-password" required minLength={12} maxLength={256} />} />
        </Command>}
      </Dialog>} />
    <Filters label={t('users')}><form className="grid items-end gap-3 md:grid-cols-[1fr_1fr_auto]" onSubmit={event => {
      event.preventDefault()
      const data = new FormData(event.currentTarget)
      setFilters({ name: String(data.get('name')).trim(), group: String(data.get('group')) })
      changePage('')
    }}>
      <Field label={t('search')} control={<Input type="search" name="name" defaultValue={name} />} />
      <Field label={t('group')} control={<Input name="group" defaultValue={group} inputMode="numeric" pattern="[1-9][0-9]*" />} />
      <Button intent="secondary" label={t('apply')} type="submit" />
    </form></Filters>
    <ReadState query={users} />
    {users.data && <>
      {selected.size > 0 && <Section title={t('batchCount', { count: selected.size })}>
        <ChangeMembers key={JSON.stringify([...selected])} members={users.data.items.filter(u => selected.has(u.id))}
          stale={users.data.items.some(u => selected.has(u.id) && selected.get(u.id) !== u.revision)
            || selected.size !== users.data.items.filter(u => selected.has(u.id)).length}
          done={() => setSelected(new Map())} />
      </Section>}
      <ListDetail title={current?.display_name ?? t('users')} onClose={() => setDetail('')} list={<>
        <Records caption={t('users')} rows={users.data.items} getRowId={u => u.id} getRowLabel={u => u.display_name} revision={u => u.revision}
          selection={{ kind: 'explicit', revisions: selected }} onSelect={setSelected} columns={[
            { header: t('name'), cell: ({ row: { original: u } }) => <button className="min-h-row text-left underline" type="button"
              aria-expanded={u.id === detail} onClick={() => setDetail(u.id === detail ? '' : u.id)}>{u.display_name} · #{u.id}</button> },
            { header: t('status'), accessorFn: u => t(u.enabled ? 'enabled' : 'disabled') },
            { header: t('groups'), accessorFn: u => u.groups.join(', ') || '—' },
            { header: t('concurrency'), accessorKey: 'capacity' }, { header: 'RPM', accessorKey: 'rpm' },
          ]} />
        <LoadMore cursor={users.data.next_cursor} next={changePage} back={before ? () => changePage('') : undefined} />
      </>}>
        {current && <Suspense fallback={t('app:loading')}><UserDetails key={current.id + ':' + current.revision} user={current} /></Suspense>}
      </ListDetail>
    </>}
  </>
}
