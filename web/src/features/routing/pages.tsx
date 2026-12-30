import { CreateGroup } from './CreateGroup'
import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Field } from '../../shared/ui/Field'
import { Button } from '../../shared/ui/Button'
import { RequestStatus } from '../../shared/ui/RequestStatus'
import { ErrorRules } from './ErrorRules'

function Dispatch({ group }: { group: Schema['GroupView'] }) {
  const { t } = useTranslation('routing')
  const path = { id: group.id }
  const plan = useRead('getDispatch', { path })
  const change = useMutation({
    mutationFn: (body: Schema['DispatchView']) => api('setDispatch', {
      path, body, header: { 'Idempotency-Key': crypto.randomUUID() },
    }),
    onSettled: () => plan.refetch(),
  })
  const factors = useMutation({
    mutationFn: (form: FormData) => api('setMemberFactors', {
      path, header: { 'Idempotency-Key': crypto.randomUUID() },
      body: {
        user_ids: String(form.get('users')).trim().split(/[\s,]+/),
        factor: String(form.get('factor')) || null,
      },
    }),
    onSettled: () => plan.refetch(),
  })
  const data = plan.data
  return <article className="grid min-w-0 gap-4 lg:grid-cols-[2fr_1fr] lg:items-start">
    <section className="panel grid min-w-0 gap-4">
      <h2 className="text-lg font-semibold">{group.name} · {group.platform} · #{group.id}</h2>
      <p className="break-all text-sm text-secondary">{group.models.join(', ')}</p>
      <RequestStatus state={plan} />
      {data && <form key={data.revision} className="grid gap-4" onSubmit={event => {
        event.preventDefault()
        const form = new FormData(event.currentTarget)
        const rules = form.getAll('cause').flatMap(cause => {
          const status = Number(form.get('status-' + cause))
          const retry = Number(form.get('retry-' + cause))
          return status ? [{ cause: String(cause), public_status: status, retry_seconds: [429,503].includes(status) && retry ? retry : null }] : []
        })
        change.mutate({ revision: data.revision, min_margin_bps: Number(form.get('margin')), buffer_bps: Number(form.get('buffer')), rules })
      }}>
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label={t('margin')} control={<input className="control" required type="number" name="margin" defaultValue={data.min_margin_bps} min="0" max="10000" />} />
          <Field label={t('buffer')} control={<input className="control" required type="number" name="buffer" defaultValue={data.buffer_bps} min="0" max="10000" />} />
        </div>
        <p className="text-sm text-secondary">{t('hint')}</p>
        <ErrorRules rules={data.rules} />
        <RequestStatus state={change} />
        {change.isSuccess && <p role="status">{t('saved')}</p>}
        <Button intent="primary" type="submit" label={t('save')} busy={change.isPending} />
      </form>}
    </section>
    <form className="panel grid min-w-0 gap-4" onSubmit={event => {
      event.preventDefault()
      factors.mutate(new FormData(event.currentTarget))
    }}>
      <h2 className="text-lg font-semibold">{t('pricing')}</h2>
      <Field label={t('users')} control={<textarea className="control" name="users" required rows={3} />} />
      <Field label={t('factor')} hint={t('clear')} control={<input name="factor" type="number" min="0.00000001" max="100" step="0.00000001" className="control" />} />
      <RequestStatus state={factors} />
      {factors.isSuccess && <p role="status">{t('saved')}</p>}
      <Button type="submit" intent="secondary" busy={factors.isPending} label={t('apply')} />
    </form>
  </article>
}

export function GroupList() {
  const { t } = useTranslation('routing')
  const groups = useRead('listGroups', {})
  const [id, setId] = useState('')
  const selected = groups.data?.items.find(g => g.id === id) ?? groups.data?.items[0]
  const rebuild = useMutation({ mutationFn: () => api('rebuildCandidates', {}) })
  return <section className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <CreateGroup created={group => { setId(group); void groups.refetch() }} />
    <RequestStatus state={groups} />
    <div className="flex flex-wrap items-center gap-3">
      <select className="control min-w-0 max-w-sm" aria-label={t('group')} value={selected?.id ?? ''} onChange={e => setId(e.target.value)}>
        {groups.data?.items.map(g => <option key={g.id} value={g.id}>{g.name} · #{g.id}</option>)}
      </select>
      <Button intent="secondary" label={t('rebuild')} busy={rebuild.isPending} onClick={() => rebuild.mutate()} />
      {rebuild.isSuccess && <span role="status">{t('rebuilt')}</span>}
      <RequestStatus state={rebuild} />
    </div>
    {selected ? <Dispatch key={selected.id} group={selected} /> : groups.data && <p>{t('empty', { ns: 'app' })}</p>}
  </section>
}

export { GroupList as ChannelList }
