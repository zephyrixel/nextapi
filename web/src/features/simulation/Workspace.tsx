import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Field } from '../../shared/ui/Field'
import { ActionForm, intent } from './shared'
import { Checkout } from './Checkout'
import { ChatPanel } from './ChatPanel'
import { Plans } from './Finance'
import { History } from './History'

function Wallet({ owner }: { owner: string }) {
  const { t } = useTranslation('simulation')
  const wallet = useQuery({
    queryKey: ['wallet', owner],
    queryFn: ({ signal }) => api('getWallet', {}, signal),
  })
  return (
    <section className="panel grid content-start gap-4">
      <h2 className="text-lg font-semibold">{t('balance')}</h2>
      {wallet.isError && <p role="alert">{t('failed')}</p>}
      {wallet.data && (
        <dl className="flex flex-wrap gap-x-8 gap-y-3">
          {(['available', 'held'] as const).map(field => (
            <div key={field}>
              <dt className="text-sm text-secondary">{t(field)} · {wallet.data.currency}</dt>
              <dd className="text-2xl font-semibold tabular-nums">{wallet.data[field]}</dd>
            </div>
          ))}
        </dl>
      )}
      <Plans owner={owner} />
      <Checkout owner={owner} />
    </section>
  )
}

export function Workspace({ user }: { user: Schema['Me'] }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const [identity, setIdentity] = useState<Schema['KeyCreated']>()
  const [selection, selectGroup] = useState('')
  const group = user.groups.includes(selection) ? selection : user.groups[0] ?? ''
  const [selected, selectCall] = useState('')
  const keys = useQuery({ queryKey: ['keys', user.id], queryFn: ({ signal }) => api('listKeys', {}, signal) })
  const catalog = useQuery({
    queryKey: ['models', user.id, group],
    queryFn: ({ signal }) => api('capabilities', { query: { group_id: group } }, signal),
    enabled: !!group,
  })
  const models = catalog.data?.entries.filter(e => e.billable).flatMap(e => e.models) ?? []
  const active = keys.data?.items.some(key => key.id === identity?.identity.id && key.active)
  const material = active && identity?.identity.group_ids.includes(group) ? (identity.delivery ?? undefined) : undefined
  async function refreshCall(id: string) {
    selectCall(id)
    await Promise.all(['wallet', 'usage', 'call', 'plans'].map(item => cache.invalidateQueries({ queryKey: [item, user.id] })))
  }
  return (
    <>
      <div className="grid gap-5 lg:grid-cols-2">
        <Wallet owner={user.id} />
        <section className="panel grid content-start gap-4">
          <h2 className="text-lg font-semibold">{t('access')}</h2>
          {user.groups.length === 0 ? <p>{t('noGroup')}</p> : (
            <ActionForm label={t('key')} submit={async data => {
              const amount = String(data.get('quota')).trim()
              const quota = amount ? { currency: 'USD', amount } : null
              setIdentity(await api('createKey', { header: intent(), body: { label: 'Chat', group_ids: [group], address_policy: [], quota } }))
              await keys.refetch()
            }}>
              <Field label={t('quota')} control={<input name="quota" inputMode="decimal" className="control" />} />
              <Field label={t('group')} control={
                <select className="control" value={group} onChange={e => selectGroup(e.target.value)}>
                  {user.groups.map(id => <option key={id}>{id}</option>)}
                </select>
              } />
            </ActionForm>
          )}
          {material && <p role="status" className="text-sm text-secondary">{t('live')}</p>}
          {keys.isError && <p role="alert">{t('failed')}</p>}
          {keys.data?.items.filter(k => k.active).map(key => (
            <ActionForm key={key.id} label={t('forget')} submit={async () => {
              await api('revokeKey', { path: { id: key.id }, header: { ...intent(), 'If-Match': '"'+key.revision+'"' } })
              if (key.id === identity?.identity.id) setIdentity(undefined)
              await keys.refetch()
            }}>
              <span className="self-center">{key.label} #{key.id} · {t('group')} {key.group_ids.join(', ')}</span>
            </ActionForm>
          ))}
        </section>
      </div>
      <div className="grid items-start gap-5 lg:grid-cols-2">
        <ChatPanel key={group} models={models} material={material} refresh={refreshCall} />
        <History owner={user.id} selected={selected} select={selectCall} />
      </div>
    </>
  )
}
