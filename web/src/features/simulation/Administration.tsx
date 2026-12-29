import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { ActionForm, Input, intent } from './shared'
import { Field } from '../../shared/ui/Field'
import { Switch } from '../../shared/ui/Switch'
import { BatchCapacity } from './BatchCapacity'
import { Finance } from './Finance'
import { Inspection } from './Inspection'

function Accounts({ owner, group }: { owner: string; group: Schema['GroupView'] }) {
  const { t } = useTranslation('simulation')
  const [failed, setFailed] = useState(false)
  const accounts = useQuery({
    queryKey: ['accounts', owner],
    queryFn: ({ signal }) => api('listAccounts', {}, signal),
  })
  const rows = accounts.data?.items.filter(a => a.group_ids.includes(group.id)) ?? []
  return (
    <section className="grid content-start gap-4">
      <h3 className="font-semibold">{t('accounts')}</h3>
      <ActionForm label={t('add')} submit={async data => {
        await api('createAccount', {
          header: intent(),
          body: {
            name: String(data.get('name')), capacity: Number(data.get('capacity')), group_ids: [group.id],
            platform: group.platform, access_mode: 'local', enabled: true, cost_multiplier: '0.5',
          },
        })
        await accounts.refetch()
      }}>
        <Input name="name" />
        <Input name="capacity" initial="4" numeric />
      </ActionForm>
      {rows.map(row => (
        <Switch key={row.id} label={row.name+' · #'+row.id+' · '+row.capacity} checked={row.enabled} onCheckedChange={async enabled => {
          setFailed(false)
          try {
            await api('updateAccount', { path: { id: row.id }, header: { ...intent(), 'If-Match': '"'+row.revision+'"' }, body: { enabled } })
          } catch { setFailed(true) }
          await accounts.refetch()
        }} />
      ))}
      {rows.length > 1 && <BatchCapacity accounts={rows} refresh={accounts.refetch} />}
      {(failed || accounts.isError) && <p role="alert">{t('unknown')}</p>}
    </section>
  )
}

function Pricing({ group, model }: { group: string; model: string }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const [preview, setPreview] = useState<Schema['Preview']>()
  return (
    <section className="grid content-start gap-4">
      <h3 className="font-semibold">{t('model')} · {model}</h3>
      <ActionForm label={t('publish')} submit={async data => {
        const output = String(data.get('outputPrice')).trim()
        const cached = String(data.get('cachedInputPrice')).trim()
        const flex = String(data.get('flexMultiplier')).trim()
        await api('createPrice', {
          header: intent(),
          body: {
            group_id: group, model, model_basis: 'requested', dimension: 'total_tokens', source: 'explicit',
            unit: 'token', price: { amount: String(data.get('price')), currency: 'USD' }, denominator: '1',
            ...(output && { output_unit_price: output }),
            ...(cached && { cached_input_unit_price: cached }),
            ...(flex && { flex_multiplier: flex }),
            units_from: '0', multipliers: [], from: new Date().toISOString(), to: '2100-01-01T00:00:00Z', timezone: 'UTC',
          },
        })
        setPreview(undefined)
        await cache.invalidateQueries({ queryKey: ['models'] })
      }}>
        <Input name="price" initial="1" />
        <Field label={t('outputPrice')} hint={t('sameRate')}
          control={<input className="control" name="outputPrice" inputMode="decimal" />} />
        <Field label={t('cachedInputPrice')} hint={t('cacheHint')}
          control={<input className="control" name="cachedInputPrice" inputMode="decimal" />} />
        <Field label={t('flexMultiplier')} hint={t('flexHint')}
          control={<input className="control" name="flexMultiplier" inputMode="decimal" />} />
      </ActionForm>
      <ActionForm label={t('preview')} submit={async data => {
        setPreview(undefined)
        setPreview(await api('previewRoute', { body: {
          group_id: group, model, operation: 'chat', transport: 'sse', required_features: [],
          service_tier: String(data.get('serviceTier')),
          cached_input_tokens: Number(data.get('cachedInput')),
          meter: [
            { dimension: 'input_tokens', unit: 'token', value: String(data.get('inputTokens')) },
            { dimension: 'output_tokens', unit: 'token', value: String(data.get('outputTokens')) },
          ],
        } }))
      }}>
        <Field label={t('serviceTier')} control={
          <select name="serviceTier" className="control">
            <option value="default">{t('standardTier')}</option>
            <option value="flex">Flex</option>
          </select>
        } />
        <Input name="inputTokens" initial="10" numeric />
        <Field label={t('cachedInput')}
          control={<input required className="control" type="number" min="0" name="cachedInput" defaultValue="0" />} />
        <Input name="outputTokens" initial="8" numeric />
      </ActionForm>
      {preview && (
        <div role="status" className="rounded-control bg-canvas p-3">
          <p>v{preview.revision} · {t('estimatedCharge')} {preview.price?.amount} USD</p>
          <ol>{preview.candidates.map(c => <li key={c.account_id}>{c.rank}. #{c.account_id} · {c.upstream_model}</li>)}</ol>
          {preview.exclusions.map(c => <p key={c.account_id}>#{c.account_id} · {t('disabled')}</p>)}
        </div>
      )}
    </section>
  )
}

export function Administration({ user }: { user: Schema['Me'] }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const [selected, select] = useState('')
  const groups = useQuery({
    queryKey: ['groups', user.id],
    queryFn: ({ signal }) => api('listGroups', {}, signal),
  })
  const current = groups.data?.items.find(g => g.id === selected) ?? groups.data?.items[0]
  return (
    <section className="panel grid gap-5">
      <h2 className="text-lg font-semibold">{t('configure')}</h2>
      <ActionForm label={t('create')} submit={async data => {
        const row = await api('createGroup', { header: intent(), body: {
          platform: String(data.get('platform')), name: String(data.get('name')), member_ids: [String(data.get('member'))], models: [String(data.get('model'))], mixed: false,
        } })
        select(row.id)
        await Promise.all([groups.refetch(), cache.invalidateQueries({ queryKey: ['session'] })])
      }}>
        <Input name="name" />
        <Field label={t('platform')} control={
          <select className="control" name="platform">
            <option value="simulated">{t('simulated')}</option>
            <option value="compatible">{t('compatible')}</option>
          </select>
        } />
        <Input name="member" initial={user.id} numeric />
        <Input name="model" initial="local" />
      </ActionForm>
      {groups.isError && <p role="alert">{t('failed')}</p>}
      {current && (
        <>
          <Field label={t('groups')} control={
            <select className="control" value={current.id} onChange={e => select(e.target.value)}>
              {groups.data?.items.map(g => <option key={g.id} value={g.id}>{g.name} · #{g.id} · {t(g.platform)}</option>)}
            </select>
          } />
          <div className="grid gap-6 lg:grid-cols-2" key={current.id}>
            <Accounts owner={user.id} group={current} />
            {current.models.map(model => <Pricing key={model} group={current.id} model={model} />)}
          </div>
        </>
      )}
      <Inspection editable />
      {current && <Finance group={current.id} owner={user.id} />}
    </section>
  )
}
