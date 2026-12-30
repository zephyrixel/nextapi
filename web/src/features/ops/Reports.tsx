import { useTranslation } from 'react-i18next'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Clock, Command, Details, ReadState, Records, Section, useMember, useResource } from './admin'

export default function Reports() {
  const { t } = useTranslation('ops')
  const { can } = useMember()
  const query = useResource('reports', {})
  const data = query.data
  return <Section title={t('reports')}>
    <ReadState query={query} />
    {data && <>
      <Details items={[[t('configured'), t(data.configured ? 'yes' : 'no')]]} />
      <Command key={data.settings.hour_utc + '/' + data.settings.enabled} op="subscribeReports"
        action={can('operations') ? 'operations' : 'moderation'} label={t('saveReports')} invalidate={['reports']}
        params={(f, header) => ({ header, body: { enabled: f.has('enabled'), hour_utc: Number(f.get('hour_utc')) } })}>
        <label><input name="enabled" type="checkbox" defaultChecked={data.settings.enabled} /> {t('subscribed')}</label>
        <Field label={t('reportTime')} control={<Input name="hour_utc" type="number" min={0} max={23} required defaultValue={data.settings.hour_utc} />} />
      </Command>
      {can('operations') && <Command op="testReport" action="operations" label={t('testReport')} repeatable
        disabled={!data.configured || !data.settings.enabled} invalidate={['reports']} confirm={t('confirmReport')}
        params={(_, header) => ({ header })} />}
      <Records rows={data.deliveries} caption={t('deliveries')} getRowId={r => r.id} columns={[
        { header: t('time'), cell: ({ row }) => <Clock value={row.original.created_at} /> }, { header: t('type'), accessorKey: 'kind' },
        { header: t('state'), accessorKey: 'state' }, { header: t('attempts'), accessorKey: 'attempts' },
      ]} />
    </>}
  </Section>
}
