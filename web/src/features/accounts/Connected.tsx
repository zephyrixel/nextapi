import { useState, lazy, Suspense } from 'react'
import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'
import type { Output, Schema } from '@/api/http'
import { Clock, ListDetail, PageHeader, ReadState, Records, Section, useCollection, useWidth } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import type { AccountSession } from './AccountCard'
import { SelectionBar } from './SelectionBar'
import { AccountFilters } from './AccountFilters'
import { useAccountGuard } from './useAccountGuard'

const AccountDetails = lazy(() => import('./AccountCard'))
const Create = lazy(() => import('./Create'))

export function AccountList() {
  const { t } = useTranslation('accounts')
  const [creating, setCreating] = useState(false)
  const [search, setSearch] = useSearchParams()
  const [name, setName] = useState('')
  const [filtering, setFiltering] = useState(false)
  const [selected, setSelected] = useState<ReadonlyMap<string, string>>(new Map())
  const [limitReached, setLimitReached] = useState(false)
  const [session, setSession] = useState<AccountSession>({ id: '', tab: 'basic' })
  const dirty = !!(session.basic || session.capacity)
  const [results, setResults] = useState<Output<'changeAccounts'>>([])
  const [container, width] = useWidth()
  const compact = width < 720
  const platform = search.get('platform') ?? ''
  const enabled = search.get('enabled') ?? ''
  const filtered = !!(platform || name || enabled)
  const accounts = useCollection('listAccounts', filtered ? 'search' : 'browse')
  const rows = accounts.data?.items ?? []
  const term = name.toLowerCase()
  const matches = rows.filter(a => (!platform || a.platform === platform) && (!enabled || String(a.enabled) === enabled)
    && (a.name + ' ' + a.id).toLowerCase().includes(term))
  const scope = JSON.stringify([name, platform, enabled])
  const account = rows.find(row => row.id === session.id)
  const { request, resolve, pending } = useAccountGuard(dirty, selected.size > 0, clear)
  const clearing = pending === 'selection'

  function openAccount(id: string) {
    if (id !== session.id) request('draft', () => setSession({ id, tab: 'basic' }))
  }
  function toggleCreate(open: boolean) {
    if (!open) return setCreating(false)
    request('draft', () => {
      setSession({ id: '', tab: 'basic' })
      setCreating(true)
    })
  }
  function clear() {
    setSelected(new Map())
    setLimitReached(false)
  }
  const state = (row: Schema['AccountView']) => <div className="grid gap-1">
    <span className={row.enabled ? 'text-success' : 'text-muted-foreground'}>{t(row.enabled ? 'active' : 'paused')}</span>
    <span className="text-xs">{t(row.configured ? 'ready' : 'incomplete')}</span>
  </div>
  return <>
    <PageHeader title={t('title')} description={accounts.data && <>{t('summary', { count: rows.length })} · <Clock value={accounts.data.as_of} /></>}
      action={<Dialog open={creating} onOpenChange={toggleCreate} title={t('create')} description={t('createHint')}
        trigger={<Button disabled={selected.size > 0} label={t('create')} intent="primary" />}>
        {creating && <Suspense fallback={t('app:loading')}><Create done={id => { setCreating(false); setName(''); setSearch({}, { replace: true }); openAccount(id) }} /></Suspense>}
      </Dialog>} />
    <ListDetail title={account?.name ?? t('title')} onClose={() => openAccount('')} list={
      <section ref={container} className="panel grid min-w-0 grid-cols-1 gap-4">
        <ReadState query={accounts} />
        {accounts.data && <>
          {selected.size ?
            <SelectionBar accounts={matches} selected={selected} limitReached={limitReached}
              changeFilters={() => request('selection', () => setFiltering(true))}
              clear={clear} done={data => { setResults(data); clear() }} /> :
            <AccountFilters loadPlatforms={accounts.loadAll} scope={scope} name={name} platform={platform} enabled={enabled} compact={compact}
              platforms={[...new Set(rows.map(a => a.platform))]} filtering={filtering} setFiltering={setFiltering}
              apply={(value, params) => {
                setName(value)
                setSearch(params, { replace: true })
                setFiltering(false)
                if (!dirty) openAccount('')
              }} />}
          {!filtered && !rows.length && <p>{t('emptyList')}</p>}
          <Records more={accounts} key={scope} filtered={filtered} rows={matches} getRowId={a => a.id}
            caption={t('localCount', { count: matches.length })}
            selection={{ kind: 'explicit', revisions: selected }} getRowLabel={a => t('accountLabel', { name: a.name })}
            revision={a => a.revision} refreshing={accounts.isFetching}
            onSelect={next => { setLimitReached(next.size > 100); if (next.size <= 100) { setSelected(next); setResults([]) } }}
            pageSize={20} sortBy={{ name: a => a.name, capacity: a => a.capacity }} columns={[
              { id: 'name', header: t('name'), accessorKey: 'name', cell: ({ row: { original: a } }) => <>
                <button type="button" className="min-h-6 text-left font-medium underline underline-offset-4" aria-expanded={session.id === a.id}
                  onClick={() => openAccount(a.id)}>{a.name}</button>
                <p className="text-xs text-muted-foreground">{a.platform} · <code>#{a.id}</code></p></> },
              { header: t('state'), cell: ({ row }) => state(row.original) },
              ...compact ? [] : [
                { header: t('group'), accessorFn: (a: Schema['AccountView']) => a.group_ids.join(', ') },
                { header: t('access'), accessorKey: 'access_mode' },
                { id: 'capacity', header: t('capacity'), accessorKey: 'capacity' },
              ],
            ]} />
          {results.length > 0 && <Records caption={t('results')} rows={results} getRowId={r => r.id} columns={[
            { header: t('name'), accessorKey: 'id' }, { header: t('state'), accessorKey: 'status' },
            { header: t('reason'), accessorKey: 'code' }, { header: t('revision'), accessorKey: 'revision' },
          ]} />}
        </>}
      </section>
    }>
      {account && <Section title={account.name}>
        <Suspense fallback={t('app:loading')}>
          <AccountDetails key={account.id} session={session}
            update={changes => setSession(prev => prev.id === account.id ? { ...prev, ...changes } : prev)} />
        </Suspense>
      </Section>}
    </ListDetail>
    {pending && <Dialog open onOpenChange={open => { if (!open) resolve(false) }}
      title={t(clearing ? 'changeFilters' : 'unsaved')}
      description={t(clearing ? 'discardSelected' : 'discardHint')}>
      <div className="flex flex-wrap justify-end gap-2">
        <Button label={t(clearing ? 'cancel' : 'stay')} intent="secondary" autoFocus onClick={() => resolve(false)} />
        <Button label={t(clearing ? 'clear' : 'discard')} intent="danger" onClick={() => resolve(true)} />
      </div>
    </Dialog>}
  </>
}
