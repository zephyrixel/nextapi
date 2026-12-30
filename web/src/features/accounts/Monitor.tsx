import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Clock, Command, Details, ReadState, Records, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

function Policy({ id, plan }: { id: string; plan: Schema['MonitorView'] }) {
  const { t } = useTranslation('accounts')
  const date = plan.paused_until ? new Date(plan.paused_until) : null
  const until = date && date.getTime() > Date.now() ? new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0,16) : ''
  return <Command op="setAccountPolicy" action="set_account_policy" label={t('savePolicy')} invalidate={['accountMonitor', 'getAccount', 'listAccounts']}
    params={(data, header) => {
      const pause = String(data.get('paused_until'))
      return { header, body: {
        accounts: [{ id, revision: plan.revision }], seconds: Number(data.get('seconds')) || null,
        proxy: String(data.get('proxy')) || null, paused_until: pause ? new Date(pause).toISOString() : null,
      } }
    }}>
    <div className="grid min-w-0 gap-3 lg:grid-cols-3">
      <Field label={t('proxy')} control={<select className="control" name="proxy" defaultValue={plan.proxy ?? ''}>
        <option value="">{t('direct')}</option>
        {plan.proxy && !plan.proxies.some(p => p.name === plan.proxy) && <option value={plan.proxy}>{plan.proxy} · {t('expiredProxy')}</option>}
        {plan.proxies.map(p => <option key={p.name} value={p.name}>{p.name}{p.active !== p.name && ' → ' + p.active}</option>)}
      </select>} />
      <Field label={t('interval')} hint={t('intervalHint')} control={<Input type="number" name="seconds" min="60" max="600" defaultValue={plan.seconds ?? ''} />} />
      <Field label={t('until')} control={<Input type="datetime-local" name="paused_until" defaultValue={until} />} />
    </div>
  </Command>
}

export default function Monitor({ id, modelsOnly }: { id: string; modelsOnly?: boolean }) {
  const { t } = useTranslation('accounts')
  const path = { id }
  const monitor = useResource('accountMonitor', { path })
  const plan = monitor.data
  if (!plan) return <ReadState query={monitor} />
  const { sampled, proposed, applied, samples } = plan
  const latest = samples[0]
  const fresh = () => !!sampled && latest?.directory === 'ok' && Date.now() - Date.parse(sampled) <= 600000
  return <>
    <ReadState query={monitor} />
    {!modelsOnly && <>
      <Details items={[
        [t('remaining'), latest?.fresh && latest.remaining_percent != null ? latest.remaining_percent + '%' : t('unknown')],
        [t('resetTime'), <Clock value={latest?.resets_at} />], [t('next'), <Clock value={plan.next} />],
        [t(plan.candidate_revision === plan.snapshot_revision ? 'snapshot' : 'pendingSnapshot'), (plan.snapshot_revision ?? '—') + ' / ' + plan.candidate_revision],
        [t('until'), <Clock value={plan.paused_until} />],
      ]} />
      <Records caption={t('samples')} getRowId={r => r.at + r.origin} rows={samples} pageSize={10} columns={[
        { header: t('checked'), cell: ({ row }) => <Clock value={row.original.at} /> },
        { header: t('origin'), accessorKey: 'origin' }, { header: t('state'), accessorKey: 'status' },
        { header: t('fresh'), accessorFn: r => t(r.fresh ? 'yes' : 'no') }, { header: t('duration'), accessorKey: 'duration_ms' },
        { header: t('proxy'), accessorFn: r => r.proxy ?? t('direct') }, { header: t('models'), accessorKey: 'directory' },
      ]} />
      <Policy key={plan.revision} id={id} plan={plan} />
    </>}
    <h3 className="font-semibold">{t('models')}</h3>
    <Details items={[
      [t('applied'), applied?.join(', ') ?? t('configured')], [t('proposed'), <Clock value={sampled} />],
      [t('added'), proposed?.filter(m => !applied?.includes(m)).join(', ') || '—'],
      [t('removed'), proposed && applied?.filter(m => !proposed.includes(m)).join(', ') || '—'],
    ]} />
    {sampled && proposed && <>
      {!proposed.length && <p className="text-warning">{t('emptyDirectory')}</p>}
      {!fresh() && <p>{t('oldProbe')}</p>}
      <Command op="applyModelDirectory" action="sync_models" label={t('applyModels')} disabled={!fresh()} confirm={t('syncConfirm', { count: proposed.length })}
        invalidate={['accountMonitor', 'getAccount']} params={(_, header) => fresh() ? { path, header, body: { sampled, models: proposed } } : null} />
    </>}
  </>
}
