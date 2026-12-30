import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Amount, Instant, Pager, ReadStatus } from './Details'
import { useBenefits, useCursor } from './queries'

function Benefit({ record }: { record: Schema['VoucherRecord'] }) {
  const { t } = useTranslation('subscriptions')
  if (record.concurrency != null) return <>{t('concurrency', { value: record.concurrency })}</>
  if (record.group_id && record.days != null) {
    return <>
      {t('subscriptionCredit', { group: record.group_id, days: record.days })} <Amount amount={record.amount} />
    </>
  }
  return <>{t('walletCredit')} <Amount amount={record.amount} /></>
}

export function RedemptionHistory({ cursor }: { cursor: ReturnType<typeof useCursor> }) {
  const { t } = useTranslation('subscriptions')
  const { data, status } = useBenefits('myRedemptions', { query: cursor.query })
  return <section className="panel grid min-w-0 gap-3">
    <h2 ref={cursor.heading} tabIndex={-1} className="text-lg font-semibold">{t('history')}</h2>
    <ReadStatus status={status} asOf={data?.as_of} />
    {data && (data.items.length ? <ol className="divide-y">
      {data.items.map(row => <li key={row.id} className="grid gap-1 py-3">
        <p className="font-medium"><Benefit record={row} /></p>
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm text-muted-foreground">
          <code>#{row.id}</code>
          {row.redeemed_at && <Instant value={row.redeemed_at} />}
        </div>
      </li>)}
    </ol> : <p className="text-muted-foreground">{t('noRedemptions')}</p>)}
    <Pager cursor={cursor} next={data?.next_cursor} />
  </section>
}
