import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import type { Schema } from '@/api/http'
import { Choices, Command, Details, ReadState, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

const Authorization = lazy(() => import('./Authorization'))
const AccountUsage = lazy(() => import('./AccountUsage'))
const Monitor = lazy(() => import('./Monitor'))

export default function AccountDetails({ id }: { id: string }) {
  const { t } = useTranslation('accounts')
  const [tab, setTab] = useState('basic')
  const query = useResource('getAccount', { path: { id } })
  const account = query.data
  return <div className="grid min-w-0 grid-cols-1 gap-4">
    <ReadState query={query} />
    {account && <>
      <Choices label={account.name} value={tab} onChange={setTab} options={[
        ['basic', t('basic')], ['capacity', t('capacity')], ['auth', t('authorization')], ['models', t('models')],
      ]} />
      <Details items={[[t('platform'), account.platform], [t('access'), account.access_mode],
        [t('group'), account.group_ids.join(', ')], [t('revision'), account.revision]]} />
      {(tab === 'basic' || tab === 'capacity') && <Edit key={tab} account={account} etag={query.etag} capacity={tab === 'capacity'} />}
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

function Edit({ account, etag, capacity }: { account: Schema['AccountView']; etag: string | undefined; capacity: boolean }) {
  const { t } = useTranslation('accounts')
  const [base, setBase] = useState(account)
  const groups = useResource('listGroups', {}, !capacity)
  const changed = base.revision !== account.revision
  const values = (a: Schema['AccountView']) => capacity ? a.capacity : [a.name, a.cost_multiplier, a.group_ids.join(', '), t(a.enabled ? 'active' : 'paused')].join(' · ')
  return <>
    {!capacity && <ReadState query={groups} />}
    {changed && <Details items={[[t('original'), values(base)], [t('current'), values(account)]]} />}
    {!etag && <p role="alert">{t('missingVersion')}</p>}
    <Command key={base.revision} op="updateAccount" label={t('save')} action="update_account" invalidate={['listAccounts', 'getAccount', 'accountMonitor']}
      disabled={!etag || (!capacity && !groups.data)} confirm={changed ? t('overwrite') : t('editName', { name: account.name })}
      params={(data, header) => {
        if (!etag) return null
        const body: Schema['AccountPatch'] = {}
        if (capacity) body.capacity = Number(data.get('capacity'))
        else {
          const name = String(data.get('name')).trim()
          const cost = String(data.get('cost_multiplier'))
          const ids = data.getAll('group_ids').map(String)
          if (name !== base.name) body.name = name
          if (cost !== (base.cost_multiplier ?? '1')) body.cost_multiplier = cost
          if (data.has('enabled') !== base.enabled) body.enabled = !base.enabled
          if (ids.length !== base.group_ids.length || ids.some(id => !base.group_ids.includes(id))) body.group_ids = ids
        }
        if (!Object.keys(body).length) return null
        return { path: { id: account.id }, header: { ...header, 'If-Match': etag }, body }
      }} onDone={setBase}>
      {capacity ? <>
        <Details items={[[t('pool'), account.capacity_id], [t('dimension'), account.quota_dimension]]} />
        <Field label={t('capacity')} control={<Input type="number" min={1} name="capacity" required defaultValue={base.capacity} />} />
      </> : <>
        <Field label={t('name')} control={<Input name="name" required defaultValue={base.name} />} />
        <Field label={t('cost')} control={<Input type="number" name="cost_multiplier" min="0" max="1" step="any" required defaultValue={base.cost_multiplier ?? '1'} />} />
        {groups.data && <Field label={t('group')} control={<select className="control" multiple required name="group_ids" defaultValue={base.group_ids}>
          {groups.data.items.filter(g => g.platform === account.platform || base.group_ids.includes(g.id) || Object.values(g.adapters ?? {}).includes(account.platform))
            .map(g => <option key={g.id} value={g.id}>{g.name}</option>)}
        </select>} />}
        <label className="flex min-h-touch items-center gap-2"><input type="checkbox" name="enabled" defaultChecked={base.enabled} />{t('active')}</label>
      </>}
    </Command>
  </>
}
