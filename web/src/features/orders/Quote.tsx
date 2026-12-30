import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Badge } from '@/shared/ui/primitives/badge'
import { formatTender, validId, validTender } from './order'

const methods = {
  easypay: 'methods.easypay', alipay: 'methods.alipay',
  wxpay_native: 'methods.wxpay_native', wxpay_jsapi: 'methods.wxpay_jsapi',
  stripe: 'methods.stripe', airwallex: 'methods.airwallex',
} satisfies Record<Schema['PaymentMethod'], string>

type Offer = Schema['PaymentOption']

// Selection includes all displayed terms. A refreshed price cannot inherit consent.
export function quoteKey(offer: Offer) {
  const { product_id, product_revision, title, credit, bonus_minor, fee_bps, timeout_minutes, method, total } = offer
  return JSON.stringify([product_id, product_revision, title, credit, bonus_minor, fee_bps, timeout_minutes, method, total])
}

export function validOffer(offer: Offer) {
  return Object.hasOwn(methods, offer.method) && !!offer.product_id && !!offer.product_revision &&
    validTender(offer.total) && validId(offer.total.minor_units) && validTender(offer.credit) &&
    typeof offer.bonus_minor === 'string' && /^\d+$/.test(offer.bonus_minor) &&
    BigInt(offer.bonus_minor) <= BigInt(offer.credit.minor_units) &&
    Number.isInteger(offer.fee_bps) && offer.fee_bps >= 0 &&
    Number.isInteger(offer.timeout_minutes) && offer.timeout_minutes > 0
}

export function Method({ offer, selected, choose }: {
  offer: Offer
  selected: boolean
  choose: () => void
}) {
  const { t, i18n } = useTranslation('orders')
  const available = validOffer(offer)
  return <label className="grid min-w-0 cursor-pointer grid-cols-[auto_minmax(0,1fr)] items-start gap-3 rounded-panel border border-input bg-card p-4 has-checked:border-foreground has-checked:ring-1 has-checked:ring-foreground has-disabled:cursor-default">
    <input type="radio" name="offer" className="mt-1" value={quoteKey(offer)}
      checked={selected} disabled={!available} onChange={choose} />
    <span className="grid min-w-0 gap-2">
      <span className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-lg leading-[1.625rem] font-semibold">{offer.title}</span>
        {available && <Badge variant="secondary">{t(methods[offer.method])}</Badge>}
      </span>
      {available ? <>
        <span className="flex flex-wrap items-baseline justify-between gap-2 tabular-nums">
          <span>{t('credit', { amount: formatTender(offer.credit, i18n.language) })}</span>
          <strong>{formatTender(offer.total, i18n.language)}</strong>
        </span>
        <span className="text-sm text-muted-foreground">{t('terms', {
          fee: offer.fee_bps / 100, minutes: offer.timeout_minutes,
        })}</span>
      </> : <span className="text-warning">{t('unsupported')}</span>}
    </span>
  </label>
}

export function Summary({ offer }: { offer: Offer }) {
  const { t, i18n } = useTranslation('orders')
  const money = (value: Schema['Tender']) => formatTender(value, i18n.language)
  return <dl className="grid gap-3 tabular-nums [&>div]:flex [&>div]:flex-wrap [&>div]:justify-between [&>div]:gap-2 [&_dd]:text-right [&_dt]:text-muted-foreground">
    <div><dt>{t('product')}</dt><dd>{offer.title}</dd></div>
    <div><dt>{t('method')}</dt><dd>{t(methods[offer.method])}</dd></div>
    <div><dt>{t('credited')}</dt><dd>{money(offer.credit)}</dd></div>
    <div><dt>{t('bonus')}</dt><dd>{money({ ...offer.credit, minor_units: offer.bonus_minor })}</dd></div>
    <div><dt>{t('fee')}</dt><dd>{offer.fee_bps / 100}%</dd></div>
    <div><dt>{t('deadline')}</dt><dd>{t('minutes', { minutes: offer.timeout_minutes })}</dd></div>
    <div className="items-baseline border-t pt-4"><dt>{t('total')}</dt>
      <dd className="text-xl font-semibold">{money(offer.total)}</dd>
    </div>
  </dl>
}
