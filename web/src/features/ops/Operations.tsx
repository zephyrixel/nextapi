import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Choices, Clock, LoadMore, Metric, PageHeader, ReadState, Records, Section, useResource } from './admin'
import { Activity } from './Activity'

const Maintenance = lazy(() => import('./Maintenance'))

export function Operations() {
  const { t } = useTranslation('ops')
  const [tab, setTab] = useState('runtime')
  return <>
    <PageHeader description={t('overviewHint')} />
    <Choices label={t('title')} value={tab} onChange={setTab} options={[['runtime', t('runtime')], ['maintenance', t('maintenance')]]} />
    {tab === 'runtime' ? <Overview /> : <Suspense fallback={t('app:loading')}><Maintenance /></Suspense>}
  </>
}

function Overview() {
  const { t } = useTranslation('ops')
  const ingress = useResource('getIngress', {})
  const metrics = useResource('operatingMetrics', {})
  const ops = useResource('getOperations', {})
  const [source, setSource] = useState('')
  const [before, setBefore] = useState('')
  const events = useResource('systemEvents', { query: { ...source && { source }, ...before && { before } } })
  const rows = events.data?.items
  const queries = [ingress, metrics, ops, events]
  const { current } = metrics.data ?? {}
  return <>
    <Button className="justify-self-end" intent="secondary" label={t('refreshAll')}
      busy={queries.some(query => query.isFetching)}
      onClick={() => queries.forEach(query => void query.refetch())} />
    <Section title={t('ingress')}>
      <ReadState query={ingress} subject={t('ingress')} />
      {ingress.data && <>
        <p role="status" className={ingress.data.ready ? 'text-success' : 'text-destructive'}>{t(ingress.data.ready ? 'ready' : 'unavailable')}</p>
        <p className="text-sm text-muted-foreground">{t('summary')}</p>
        <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
          {(['unauthorized', 'forbidden', 'throttled', 'other'] as const).map(key => <Metric key={key} label={t(key)}>{ingress.data?.[key]}</Metric>)}
        </div>
      </>}
    </Section>
    <Section title={t('metrics')}>
      <ReadState query={metrics} subject={t('metrics')} />
      {current && <>
        <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
          <Metric label={t('occupancy')}>{current.active} / {current.capacity}</Metric>
          <Metric label="QPS">{current.qps}</Metric>
          <Metric label={t('healthy')}>{current.healthy} / {current.accounts}</Metric>
          <Metric label={t('online')}>{current.users}</Metric>
        </div>
        <Clock value={current.at} />
      </>}
      {metrics.data && <Records caption={t('models')} rows={metrics.data.models} getRowId={m => m.platform + '/' + m.model} pageSize={10} columns={[
        { header: t('model'), accessorFn: m => m.platform + ' · ' + m.model },
        { header: t('requestCount'), accessorKey: 'requests' }, { header: t('failures'), accessorKey: 'failed' },
        { header: t('pending'), accessorKey: 'pending' }, { header: '≥ 2000 ms', accessorKey: 'at_least_2000_ms' },
      ]} />}
    </Section>
    <Section title={t('providers')} action={ops.data && <Clock value={ops.data.as_of} />}>
      <ReadState query={ops} subject={t('providers')} />
      {ops.data && <Activity data={ops.data} />}
    </Section>
    <Section title={t('systemEvents')} action={<Field label={t('source')} control={<select className="control" value={source}
      onChange={e => { setSource(e.target.value); setBefore('') }}>
      <option value="">{t('all')}</option>{['gateway','probe','maintenance'].map(k => <option key={k} value={k}>{t(k)}</option>)}
    </select>} />}>
      <ReadState query={events} subject={t('systemEvents')} />
      {events.data && <p className="text-sm text-muted-foreground">{t('lastSample')} · <Clock value={events.data.last_sample} />
        {events.data.writer_fresh === false && ' · ' + t('app:stale')}</p>}
      {rows && <>
        <Records rows={rows} caption={t('systemEvents')} getRowId={r => [r.at, r.source, r.event, r.resource].join()} columns={[
          { header: t('time'), cell: ({ row }) => <Clock value={row.original.at} /> },
          { header: t('source'), accessorKey: 'source' }, { header: t('action'), accessorKey: 'event' }, { header: t('subject'), accessorKey: 'resource' },
        ]} />
        <LoadMore cursor={rows.length === 100 ? rows.at(-1)?.at : undefined} next={setBefore} back={before ? () => setBefore('') : undefined} />
      </>}
    </Section>
  </>
}
