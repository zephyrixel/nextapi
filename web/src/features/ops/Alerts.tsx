import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Field } from '../../shared/ui/Field'
import { Button } from '../../shared/ui/Button'
import { RequestStatus } from '../../shared/ui/RequestStatus'

function Rule({ rule, reload }: { rule?: Schema['AlertRule']; reload: () => void }) {
  const { t } = useTranslation('ops')
  const save = useMutation({
    mutationFn: (form: FormData | null) => {
      const header = { 'Idempotency-Key': crypto.randomUUID() }
      if (!form) return api('acknowledgeAlert', { path: { id: rule?.id ?? '' }, body: 'delete_rule', header })
      const mute = Number(form.get('mute'))
      return api('setAlert', { header, body: {
        ...rule, group_id: rule?.group_id ?? String(form.get('group')), threshold: Number(form.get('threshold')),
        muted_until: mute === -1 ? rule?.muted_until ?? null : mute ? new Date(Date.now() + mute * 60000).toISOString() : null,
      } })
    },
    onSettled: reload,
  })
  return <form className="grid items-end gap-3 border-t border-subtle pt-3 sm:grid-cols-3" onSubmit={event => {
    event.preventDefault()
    save.mutate(new FormData(event.currentTarget))
  }}>
    <Field label={t('group_id')} control={<input className="control" required name="group" pattern="[0-9]+" defaultValue={rule?.group_id} readOnly={!!rule} />} />
    <Field label={t('threshold')} control={<input className="control" required name="threshold" type="number" min="1" max="1000000" defaultValue={rule?.threshold ?? 5} />} />
    <Field label={t('mute')} control={<select className="control" name="mute">
      {rule?.muted_until && Date.parse(rule.muted_until) > Date.now() && <option value="-1">{new Date(rule.muted_until).toLocaleString()}</option>}
      <option value="0">{t('active')}</option><option value="60">1 h</option><option value="1440">24 h</option>
    </select>} />
    <div className="flex flex-wrap items-center gap-2 sm:col-span-3">
      <Button type="submit" intent={rule ? 'secondary' : 'primary'} label={t(rule ? 'save' : 'add')} busy={save.isPending} />
      {rule && <Button intent="danger" label={t('delete')} disabled={save.isPending} onClick={() => save.mutate(null)} />}
      <RequestStatus state={save} />
    </div>
  </form>
}

export function AlertInbox() {
  const { t } = useTranslation('ops')
  const alerts = useRead('listAlerts', {})
  const resolve = useMutation({
    mutationFn: (id: string) => api('acknowledgeAlert', { path: { id }, body: 'resolve_alert', header: { 'Idempotency-Key': crypto.randomUUID() } }),
    onSettled: () => alerts.refetch(),
  })
  return <div className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('alerts')}</h1>
    <RequestStatus state={alerts} />
    {alerts.data && <div className="grid items-start gap-4 lg:grid-cols-2">
      <section className="panel grid min-w-0 gap-4">
        <h2 className="text-lg font-semibold">{t('events')}</h2>
        <RequestStatus state={resolve} />
        {!alerts.data.events.length && <p>{t('empty', { ns: 'app' })}</p>}
        {alerts.data.events.map(e => <div key={e.id} className="grid gap-2 border-t border-subtle pt-3">
          <strong>{t('group_id')} {e.group_id} · {t('failed')} {e.failures}</strong>
          <time>{new Date(e.at).toLocaleString()}</time>
          {e.resolved ? <p>{t('resolved')}</p> : <Button intent="secondary" label={t('resolve')} disabled={resolve.isPending} onClick={() => resolve.mutate(e.id)} />}
        </div>)}
      </section>
      <section className="panel grid min-w-0 gap-4">
        <h2 className="text-lg font-semibold">{t('rules')}</h2>
        <Rule reload={alerts.refetch} />
        {alerts.data.rules.map(rule => <Rule key={rule.id + '/' + rule.revision} rule={rule} reload={alerts.refetch} />)}
      </section>
    </div>}
  </div>
}
