import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { StatusText } from '@/shared/ui/StatusText'
import { formatTender, fulfillmentStates, paymentStates } from '../orders/public'

function clock(seconds: number) {
  const minutes = Math.floor(seconds / 60)
  return minutes + ':' + String(seconds % 60).padStart(2, '0')
}

export function OrderSummary({ order, seconds }: { order: Schema['OrderView']; seconds: number }) {
  const { t, i18n } = useTranslation('checkout')
  const expires = Date.parse(order.expires_at)
  return <div className="grid gap-4">
    <div className="grid gap-1">
      <p className="text-sm text-muted-foreground">{t(order.status === 'pending' ? 'due' : 'total')}</p>
      <strong className="text-3xl font-semibold tracking-tight tabular-nums">
        {formatTender(order.total, i18n.language) ?? '—'}
      </strong>
    </div>
    <dl className="grid gap-2 text-sm [&>div]:flex [&>div]:flex-wrap [&>div]:justify-between [&>div]:gap-2 [&_dd]:text-right [&_dt]:text-muted-foreground">
      <div><dt>{t('number')}</dt><dd className="font-mono select-all">{order.id}</dd></div>
      <div><dt>{t('product')}</dt><dd className="font-mono">{order.product_id}</dd></div>
      <div><dt>{t('expires')}</dt><dd className="tabular-nums">
        {Number.isFinite(expires) ? <time dateTime={order.expires_at}>
          {new Date(expires).toLocaleString(i18n.language, { dateStyle: 'medium', timeStyle: 'long' })}
        </time> : '—'}
      </dd></div>
      {seconds > 0 && <div><dt>{t('remaining')}</dt>
        <dd className="font-medium tabular-nums"><span role="timer">{clock(seconds)}</span></dd></div>}
    </dl>
  </div>
}

export function OrderStatus({ order }: { order: Schema['OrderView'] }) {
  const { t } = useTranslation('checkout')
  const { status, fulfillment } = order
  const recognized = Object.hasOwn(paymentStates, status)
  const delivered = Object.hasOwn(fulfillmentStates, fulfillment)
  return <div role="status" aria-atomic="true" className="grid gap-3">
    <div className="flex flex-wrap items-baseline justify-between gap-2">
      <h2 className="font-medium">{t('state')}</h2>
      <StatusText kind={recognized ? paymentStates[status] : 'warning'}
        label={t(recognized ? 'status.' + status : 'unknown')} />
    </div>
    {status === 'paid' && <div className="flex flex-wrap items-baseline justify-between gap-2">
      <h2 className="font-medium">{t('benefits')}</h2>
      <StatusText kind={delivered ? fulfillmentStates[fulfillment] : 'warning'}
        label={t(delivered ? 'fulfillment.' + fulfillment : 'unknown')} />
    </div>}
    {recognized && status !== 'pending' && <p className="text-sm text-muted-foreground">
      {t(status === 'paid' && delivered ? 'delivery.' + fulfillment : 'detail.' + status)}
    </p>}
  </div>
}
