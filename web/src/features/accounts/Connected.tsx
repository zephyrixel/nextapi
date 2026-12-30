import { useState, lazy, Suspense } from 'react'
import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'
import type { Output, Schema } from '@/api/http'
import { Clock, ListDetail, PageHeader, ReadState, Records, Section, useResource, useWidth } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Sheet, SheetContent, SheetDescription, SheetTitle, SheetTrigger } from '@/shared/ui/primitives/sheet'

const AccountDetails = lazy(() => import('./AccountCard'))
const Batch = lazy(() => import('./Capacity'))
const Create = lazy(() => import('./Create'))

export function AccountList() {
  const { t } = useTranslation('accounts')
  const accounts = useResource('listAccounts', {})
  const [creating, setCreating] = useState(false)
  const [search, setSearch] = useSearchParams()
  const [name, setName] = useState('')
  const [filtering, setFiltering] = useState(false)
  const [selected, setSelected] = useState<ReadonlyMap<string, string>>(new Map())
  const [limitReached, setLimitReached] = useState(false)
  const [confirmClear, setConfirmClear] = useState(false)
  const [current, setCurrent] = useState('')
  const [results, setResults] = useState<Output<'changeAccounts'>>([])
  const [container, width] = useWidth()
  const compact = width < 720
  const platform = search.get('platform') ?? ''
  const enabled = search.get('enabled') ?? ''
  const rows = accounts.data?.items ?? []
  const matches = rows.filter(a => (!platform || a.platform === platform) && (!enabled || String(a.enabled) === enabled)
    && (a.name + ' ' + a.id).toLowerCase().includes(name.trim().toLowerCase()))
  const account = rows.find(row => row.id === current)
  const clear = () => { setSelected(new Map()); setLimitReached(false) }
  const filters = <form className="grid min-w-0 gap-3 md:grid-cols-[2fr_1fr_1fr_auto] md:items-end"
    key={name + search.toString()} onSubmit={event => {
      event.preventDefault()
      const form = new FormData(event.currentTarget)
      const params = new URLSearchParams()
      for (const key of ['platform', 'enabled']) {
        const value = String(form.get(key))
        if (value) params.set(key, value)
      }
      setName(String(form.get('name')))
      setSearch(params, { replace: true })
      setFiltering(false)
      setCurrent('')
    }}>
    <Field label={t('search')} control={<Input name="name" defaultValue={name} type="search" />} />
    <Field label={t('platform')} control={<select className="control" name="platform" defaultValue={platform}>
      <option value="">{t('all')}</option>
      {Array.from(new Set(rows.map(a => a.platform))).map(p => <option key={p}>{p}</option>)}
    </select>} />
    <Field label={t('state')} control={<select className="control" name="enabled" defaultValue={enabled}>
      <option value="">{t('all')}</option><option value="true">{t('active')}</option><option value="false">{t('paused')}</option>
    </select>} />
    <Button type="submit" intent="secondary" label={t('filter')} />
  </form>
  const state = (row: Schema['AccountView']) => <div className="grid gap-1">
    <span className={row.enabled ? 'text-success' : 'text-muted-foreground'}>{t(row.enabled ? 'active' : 'paused')}</span>
    <span className="text-xs">{t(row.configured ? 'ready' : 'incomplete')}</span>
  </div>
  return <>
    <PageHeader title={t('title')} description={accounts.data && <>{t('summary', { count: rows.length })} · <Clock value={accounts.data.as_of} /></>}
      action={<Dialog open={creating} onOpenChange={setCreating} title={t('create')} description={t('createHint')}
        trigger={<Button label={t('create')} intent="primary" />}>
        {creating && <Suspense fallback={t('app:loading')}><Create done={id => { setCreating(false); setName(''); setSearch({}, { replace: true }); setCurrent(id) }} /></Suspense>}
      </Dialog>} />
    <ListDetail title={account?.name ?? t('title')} onClose={() => setCurrent('')} list={
      <section ref={container} className="panel grid min-w-0 grid-cols-1 gap-4">
        <ReadState query={accounts} />
        {accounts.data && <>
          {limitReached && <p role="alert" className="text-destructive">{t('selectionLimit')}</p>}
          {selected.size > 0 && <Dialog open={confirmClear} onOpenChange={setConfirmClear} title={t('filter')} description={t('discardSelected')}
            trigger={<Button className="justify-self-start" intent="secondary" label={t('changeFilters')} />}>
            <div className="flex flex-wrap gap-2">
              <Button label={t('cancel')} intent="secondary" autoFocus onClick={() => setConfirmClear(false)} />
              <Button label={t('clear')} intent="danger" onClick={() => { clear(); setConfirmClear(false); setFiltering(compact) }} />
            </div>
          </Dialog>}
          {selected.size ? <Suspense fallback={t('app:loading')}>
            <Batch key={JSON.stringify([...selected])} accounts={rows} selected={selected}
              clear={clear} done={data => { setResults(data); clear() }} />
          </Suspense> : compact ?
            <Sheet open={filtering} onOpenChange={setFiltering}>
              <SheetTrigger asChild><Button intent="secondary" label={t('filter')} /></SheetTrigger>
              <SheetContent closeLabel={t('app:close')} className="overflow-y-auto p-4">
                <SheetTitle>{t('filter')}</SheetTitle><SheetDescription>{t('local')}</SheetDescription>{filters}
              </SheetContent>
            </Sheet> : filters}
          {!selected.size && (platform || name || enabled) && <Button intent="secondary" className="justify-self-start" label={t('reset')}
            onClick={() => { setSearch({}, { replace: true }); setName('') }} />}
          {!rows.length && <p>{t('emptyList')}</p>}
          <Records key={name + search.toString()} rows={matches} getRowId={a => a.id} caption={t('localCount', { count: matches.length })}
            selection={{ kind: 'explicit', revisions: selected }} revision={a => a.revision} refreshing={accounts.isFetching}
            onSelect={next => { setLimitReached(next.size > 100); if (next.size <= 100) { setSelected(next); setResults([]) } }}
            pageSize={20} sortBy={{ name: a => a.name, capacity: a => a.capacity }} columns={[
              { id: 'name', header: t('name'), accessorKey: 'name', cell: ({ row: { original: a } }) => <>
                <button type="button" className="min-h-row text-left font-medium underline underline-offset-4" aria-expanded={current === a.id}
                  onClick={() => setCurrent(a.id)}>{a.name}</button>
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
          <AccountDetails key={account.id} id={account.id} />
        </Suspense>
      </Section>}
    </ListDetail>
  </>
}
