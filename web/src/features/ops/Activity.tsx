import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import type { Output } from '@/api/http'
import { Clock, Records, Section } from './admin'

export function Activity({ data }: { data: Output<'getOperations'> }) {
  const { t } = useTranslation('ops')
  return <Section title={t('providers')} action={<Clock value={data.as_of} />}>
    <Records caption={t('busy')} rows={data.accounts.slice(0, 100)} getRowId={a => a.id} pageSize={10}
      sortBy={{ active: a => a.active, attempts: a => a.attempts }} columns={[
        { header: t('account'), cell: ({ row }) => <Link to={`/admin/monitor?account=${encodeURIComponent(row.id)}`}>{row.original.name}</Link> },
        { id: 'active', header: t('occupancy'), accessorFn: a => a.active + ' / ' + a.capacity },
        { id: 'attempts', header: t('attempts'), accessorKey: 'attempts' },
        { header: t('rejected'), accessorKey: 'rejected' }, { header: t('unknown'), accessorKey: 'unknown' },
        { header: t('tokens'), accessorKey: 'tokens' }, { header: 'P95 (ms)', accessorFn: a => a.p95_ms ?? '—' },
      ]} />
    <Records caption={t('cashflow')} rows={data.cashflow} getRowId={c => c.currency} columns={[
      { header: t('currency'), accessorKey: 'currency' }, { header: t('paid'), accessorKey: 'paid' },
      { header: t('received'), accessorKey: 'received_minor' }, { header: t('refunded'), accessorKey: 'refunded_minor' },
    ]} />
  </Section>
}
