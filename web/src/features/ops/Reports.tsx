import { useTranslation } from 'react-i18next'
import { Clock, Details, ReadState, Records, Section, useResource } from './admin'

// Delivery is also the name of a call enum in the generated document.
function delivery(value: unknown) {
  if (!value || typeof value !== 'object'
    || !('id' in value) || typeof value.id !== 'string'
    || !('kind' in value) || typeof value.kind !== 'string'
    || !('state' in value) || typeof value.state !== 'string'
    || !('created_at' in value) || typeof value.created_at !== 'string'
    || !('attempts' in value) || typeof value.attempts !== 'number') return []
  return [{ id: value.id, kind: value.kind, state: value.state, at: value.created_at, attempts: value.attempts }]
}

export default function Reports() {
  const { t } = useTranslation('ops')
  const query = useResource('reports', {})
  const data = query.data
  const rows = data?.deliveries.flatMap(delivery) ?? []
  return <Section title={t('reports')}>
    <ReadState query={query} />
    {data && <>
      <Details items={[
        [t('configured'), t(data.configured ? 'yes' : 'no')], [t('subscribed'), t(data.settings.enabled ? 'yes' : 'no')],
        [t('reportTime'), data.settings.hour_utc],
      ]} />
      {rows.length === data.deliveries.length ? <Records rows={rows} caption={t('deliveries')} getRowId={r => r.id} columns={[
        { header: t('time'), cell: ({ row }) => <Clock value={row.original.at} /> }, { header: t('type'), accessorKey: 'kind' },
        { header: t('state'), accessorKey: 'state' }, { header: t('attempts'), accessorKey: 'attempts' },
      ]} /> : <p role="alert">{t('app:unavailable')}</p>}
      <p className="text-sm text-muted-foreground">{t('blocked')}</p>
    </>}
  </Section>
}
