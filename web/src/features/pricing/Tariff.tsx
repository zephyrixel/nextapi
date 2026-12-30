import { useTranslation } from 'react-i18next'
import { Details, ReadState, Records, Section, useResource } from '@/features/ops/admin'

function time(minutes: number) {
  return [Math.floor(minutes / 60), minutes % 60].map(n => String(n).padStart(2, '0')).join(':')
}

export default function Tariff({ id }: { id: string }) {
  const { t } = useTranslation(['pricing', 'ops'])
  const query = useResource('getTariff', { path: { id } })
  return <Section title={t('tariff')}>
    <ReadState query={query} />
    {query.data && <>
      <Details items={[[t('usageOnly'), t(query.data.usage_only ? 'yes' : 'no')],
        [t('enforce'), t(query.data.enforce_grant_window ? 'yes' : 'no')]]} />
      <Records caption={t('periods')} rows={query.data.periods} getRowId={r => [r.zone, r.layer, r.weekdays, r.start_minute].join()} columns={[
        { header: t('zone'), accessorKey: 'zone' }, { header: t('layer'), accessorKey: 'layer' },
        { header: t('weekdays'), accessorFn: r => t(r.weekdays ? 'yes' : 'no') },
        { header: t('periods'), accessorFn: r => time(r.start_minute) + ' – ' + time(r.end_minute) },
        { header: t('factor'), accessorKey: 'factor' },
      ]} />
      <p className="text-sm text-muted-foreground">{t('ops:blocked')}</p>
    </>}
  </Section>
}
