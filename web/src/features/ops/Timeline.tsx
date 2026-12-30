import { lazy, Suspense } from 'react'
import { Link, useLocation, useParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Clock, Details, PageHeader, ReadState, Records, Section, useMember, useResource } from './admin'

const Resolution = lazy(() => import('../billing/resolution').then(module => ({ default: module.Resolution })))

export function CallTimeline() {
  const { t } = useTranslation('ops')
  const { id = '' } = useParams()
  const { admin } = useMember()
  const { state } = useLocation()
  const origin: string = typeof state?.origin === 'string' && /^\/admin\/(reviews|usage)(\?|$)/.test(state.origin) ? state.origin : ''
  const back = origin || (admin ? '/admin/usage' : '/admin/reviews')
  const query = useResource('diagnoseCall', { path: { id } })
  const data = query.data
  return <>
    <PageHeader description={<code>#{id}</code>} action={<Link to={back} state={{ focus: state?.focus ?? id, filter: state?.filter }}>{t('return')}</Link>} />
    <ReadState query={query} />
    {data && <>
      <Section title={data.call.model} action={<Clock value={data.call.created_at} />}>
        <Details items={[
          [t('rule'), data.matched_rule || '—'], [t('delivery'), t('delivery_' + data.call.delivery, { defaultValue: data.call.delivery })],
          [t('billing'), t('bill_' + data.call.billing_status, { defaultValue: data.call.billing_status })],
          [t('amount'), data.call.amount == null || data.call.billing_status === 'unknown' ? '—' : data.call.amount + ' ' + data.call.currency],
          [t('units'), data.call.units?.map(u => u.dimension + ' · ' + u.value + ' ' + u.unit).join(', ') || '—'],
          [t('tier'), data.call.service_tier], [t('cached'), data.call.cached_input_tokens],
        ]} />
        {data.exclusions.length > 0 && <Records caption={t('excluded')} rows={data.exclusions} getRowId={e => e.account_id} columns={[
          { header: t('account'), accessorKey: 'account_id' }, { header: t('cause'), accessorKey: 'reason' },
        ]} />}
      </Section>
      <Section title={t('timeline')}>
        <ol className="grid gap-3 border-l pl-4">
          {data.stages.map((stage, index) => <li key={stage.name + index} className="flex flex-wrap justify-between gap-2">
            <span>{stage.name}</span><span className="tabular-nums">{stage.duration_ms} ms</span>
          </li>)}
        </ol>
        <Records caption={t('attempts')} rows={data.attempts} getRowId={a => a.id} columns={[
          { header: '#', accessorKey: 'sequence' }, { header: t('account'), accessorKey: 'account_id' },
          { header: t('acceptance'), accessorKey: 'acceptance' }, { header: t('cause'), accessorFn: a => a.cause ?? '—' },
          { header: t('first') + ' (ms)', accessorFn: a => a.first_output_ms ?? '—' },
          { header: t('cost'), accessorFn: a => a.cost ? a.cost.amount + ' ' + a.cost.currency : '—' },
        ]} />
      </Section>
      {data.review && <Suspense fallback={t('app:loading')}><Resolution key={id} data={data} /></Suspense>}
    </>}
  </>
}
