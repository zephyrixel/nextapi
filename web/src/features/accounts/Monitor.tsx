import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

function Policy({ id, plan }: { id: string; plan: Schema['MonitorView'] }) {
  const { t } = useTranslation('accounts')
  const cache = useQueryClient()
  const save = useMutation({
    mutationFn: (data: FormData) => {
      const pause = String(data.get('until'))
      return api('setAccountPolicy', {
        header: { 'Idempotency-Key': crypto.randomUUID() },
        body: {
          accounts: [{ id, revision: plan.revision }],
          seconds: Number(data.get('seconds')) || null,
          proxy: String(data.get('proxy')) || null,
          paused_until: pause ? new Date(pause).toISOString() : null,
        },
      })
    },
    onSettled: () => Promise.all(['accounts','authorization','accountMonitor'].map(key => cache.invalidateQueries({ queryKey: [key] }))),
  })
  const date = plan.paused_until ? new Date(plan.paused_until) : null
  const until = date && date.getTime() > Date.now() ? new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0,16) : ''
  return <form className="grid gap-3" onSubmit={e => { e.preventDefault(); save.mutate(new FormData(e.currentTarget)) }}>
    <Field label={t('proxy')} control={<select className="control" name="proxy" defaultValue={plan.proxy ?? ''}>
      <option value="">{t('direct')}</option>
      {plan.proxy && !plan.proxies.some(p => p.name === plan.proxy) && <option value={plan.proxy}>{plan.proxy} · {t('expiredProxy')}</option>}
      {plan.proxies.map(p => <option key={p.name} value={p.name}>{p.name}{p.active !== p.name && ' → ' + p.active}</option>)}
    </select>} />
    <div className="grid gap-3 sm:grid-cols-2">
      <Field label={t('interval')} hint={t('intervalHint')} control={<input type="number" className="control" name="seconds" min="60" max="600" defaultValue={plan.seconds ?? ''} />} />
      <Field label={t('until')} control={<input type="datetime-local" className="control" name="until" defaultValue={until} />} />
    </div>
    <RequestStatus state={save} />
    <Button type="submit" intent="secondary" label={t('savePolicy')} busy={save.isPending} />
  </form>
}

export function Monitor({ id }: { id: string }) {
  const { t, i18n } = useTranslation('accounts')
  const path = { id }
  const monitor = useRead('accountMonitor', { path })
  const plan = monitor.data
  const sync = useMutation({
    mutationFn: (body: Schema['ModelSync']) => api('applyModelDirectory', {
      path, body, header: { 'Idempotency-Key': crypto.randomUUID() },
    }),
    onSettled: () => monitor.refetch(),
  })
  if (!plan) return <RequestStatus state={monitor} />
  const latest = plan.samples[0]
  const sampled = plan.sampled
  const proposed = plan.proposed
  const fresh = latest?.fresh && latest.remaining_percent != null
  const date = (s: string) => new Date(s).toLocaleString(i18n.language)
  return <div className="grid gap-3 border-t border-subtle pt-3">
    <div className="flex min-w-0 flex-wrap justify-between gap-1">
      <span className="min-w-0 break-all">{t('remaining')} · {fresh ? latest.remaining_percent + '%' : t('unknown')}</span>
      <span className="min-w-0 break-all text-sm text-secondary">{latest?.quota_source ?? '—'} {latest && date(latest.at)}</span>
    </div>
    {latest?.resets_at && <p>{t('resetTime')} · {date(latest.resets_at)}</p>}
    <p className="text-sm text-secondary">
      {t(plan.candidate_revision === plan.snapshot_revision ? 'snapshot' : 'pendingSnapshot')} · {plan.snapshot_revision ?? '—'} / {plan.candidate_revision}
      {plan.rebuilt_at && ' · ' + date(plan.rebuilt_at)}
    </p>
    {plan.next && <p className="text-sm">{t('next')} · {date(plan.next)}</p>}
    <details>
      <summary className="cursor-pointer text-action">{t('policy')}</summary>
      <div className="mt-3 grid gap-4">
        <Policy key={plan.revision} id={id} plan={plan} />
        {sampled && proposed && <>
          <p>{t('applied')} · {plan.applied?.join(', ') ?? t('configured')}</p>
          <p>{t('proposed')} · {date(sampled)} · {proposed.join(', ') || t('emptyDirectory')}</p>
          <Button intent="primary" disabled={latest?.directory !== 'ok' || Date.now() - Date.parse(sampled) > 600000}
            busy={sync.isPending} label={t('applyModels')} onClick={() => sync.mutate({ sampled, models: proposed })} />
          <RequestStatus state={sync} />
        </>}
        <ol className="grid max-h-60 gap-2 overflow-auto text-sm">
          {plan.samples.map(s => <li className="border-t border-subtle pt-2" key={s.at}>
            <time>{date(s.at)}</time> · {s.origin} · {s.status} · {s.duration_ms} ms · {s.proxy ?? t('direct')}
          </li>)}
        </ol>
      </div>
    </details>
  </div>
}
