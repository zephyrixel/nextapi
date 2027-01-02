import { lazy, Suspense } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import type { Schema } from '@/api/http'
import { Choices, Command, Details, ReadState, useResource, useCollection } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

const Authorization = lazy(() => import('./Authorization'))
const AccountUsage = lazy(() => import('./AccountUsage'))
const Monitor = lazy(() => import('./Monitor'))

type Account = Schema['AccountView']
type Draft = {
  base: Account
  name: string
  cost: string
  groups: string[]
  enabled: boolean
  capacity: string
}

export interface AccountSession {
  id: string
  tab: string
  basic?: Draft | undefined
  capacity?: Draft | undefined
}

interface EditorProps {
  session: AccountSession
  update: (changes: Partial<AccountSession>) => void
}

export default function AccountDetails({ session, update }: EditorProps) {
  const { t } = useTranslation('accounts')
  const { id, tab } = session
  const query = useResource('getAccount', { path: { id } })
  const account = query.data
  return <div className="grid min-w-0 grid-cols-1 gap-4">
    <ReadState query={query} />
    {account && <>
      <Choices label={account.name} value={tab} onChange={tab => update({ tab })} options={[
        ['basic', t('basic')], ['capacity', t('capacity')], ['auth', t('authorization')], ['models', t('models')],
      ]} />
      <Details items={[[t('platform'), account.platform], [t('access'), account.access_mode],
        [t('group'), account.group_ids.join(', ')], [t('revision'), account.revision]]} />
      {(tab === 'basic' || tab === 'capacity') && <Edit key={tab} account={account} etag={query.etag} session={session} update={update} />}
      <Suspense fallback={t('app:loading')}>
        {tab === 'capacity' && <AccountUsage id={id} />}
        {tab === 'auth' && (account.access_mode === 'oauth' ? <Authorization account={account} /> : <p>{t('managed')}</p>)}
        {tab === 'models' && <>
          <Monitor id={id} modelsOnly />
          <Link to={`/admin/monitor?account=${encodeURIComponent(id)}`}>{t('monitor')}</Link>
        </>}
      </Suspense>
    </>}
  </div>
}

function changes({ base, name, cost, groups, enabled, capacity }: Draft, limit: boolean) {
  const body: Schema['AccountPatch'] = {}
  if (limit) {
    if (capacity !== String(base.capacity)) body.capacity = Number(capacity)
  } else {
    if (name.trim() !== base.name) body.name = name.trim()
    if (cost !== (base.cost_multiplier ?? '1')) body.cost_multiplier = cost
    if (enabled !== base.enabled) body.enabled = enabled
    if (groups.length !== base.group_ids.length || groups.some(id => !base.group_ids.includes(id))) body.group_ids = groups
  }
  return body
}

function Edit({ account, etag, session, update }: EditorProps & { account: Account; etag: string | undefined }) {
  const { t } = useTranslation('accounts')
  const capacity = session.tab === 'capacity'
  const section = capacity ? 'capacity' : 'basic'
  const draft = session[section] ?? {
    base: account, name: account.name, cost: account.cost_multiplier ?? '1', groups: account.group_ids,
    enabled: account.enabled, capacity: String(account.capacity),
  }
  const base = draft.base
  const body = changes(draft, capacity)
  function change(fields: Partial<Draft>) {
    const next = { ...draft, ...fields }
    update({ [section]: next.name !== base.name || Object.keys(changes(next, capacity)).length ? next : undefined })
  }
  const groups = useCollection('listGroups', 'all', !capacity)
  const changed = base.revision !== account.revision
  const values = (a: Schema['AccountView']) => capacity ? a.capacity : [a.name, a.cost_multiplier, a.group_ids.join(', '), t(a.enabled ? 'active' : 'paused')].join(' · ')
  return <>
    {!capacity && <ReadState query={groups} />}
    {changed && <Details items={[[t('original'), values(base)], [t('current'), values(account)]]} />}
    {!etag && <p role="alert">{t('missingVersion')}</p>}
    <Command key={base.revision} op="updateAccount" label={t('save')} action="update_account" invalidate={['listAccounts', 'getAccount', 'accountMonitor']}
      disabled={!Object.keys(body).length || !etag || (!capacity && !groups.data)} confirm={changed ? t('overwrite') : t('editName', { name: account.name })}
      params={(_, header) => {
        if (!etag) return null
        return { path: { id: account.id }, header: { ...header, 'If-Match': etag }, body }
      }} onDone={() => update({ [section]: undefined })}>
      {capacity ? <>
        <Details items={[[t('pool'), account.capacity_id], [t('dimension'), account.quota_dimension]]} />
        <Field label={t('capacity')} control={<Input type="number" min={1} name="capacity" required value={draft.capacity}
          onChange={e => change({ capacity: e.target.value })} />} />
      </> : <>
        <Field label={t('name')} control={<Input name="name" required value={draft.name} onChange={e => change({ name: e.target.value })} />} />
        <Field label={t('cost')} control={<Input type="number" name="cost_multiplier" min="0" max="1" step="any" required value={draft.cost}
          onChange={e => change({ cost: e.target.value })} />} />
        {groups.data && <Field label={t('group')} control={<select className="control" multiple required name="group_ids" value={draft.groups}
          onChange={e => change({ groups: Array.from(e.target.selectedOptions, option => option.value) })}>
          {groups.data.items.filter(g => g.platform === account.platform || base.group_ids.includes(g.id) || Object.values(g.adapters ?? {}).includes(account.platform))
            .map(g => <option key={g.id} value={g.id}>{g.name}</option>)}
        </select>} />}
        <label className="flex min-h-touch items-center gap-2"><input type="checkbox" name="enabled" checked={draft.enabled}
          onChange={e => change({ enabled: e.target.checked })} />{t('active')}</label>
      </>}
    </Command>
  </>
}
