import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Navigate, useParams } from 'react-router'
import { api, type Schema } from '../../api/http'
import { useIntegrations } from '../../api/integrations'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

export function Products() {
  const { t, i18n } = useTranslation('orders')
  const options = useIntegrations()
  const [operation] = useState(() => crypto.randomUUID())
  const place = useMutation({
    mutationFn: ({ method, product_id, product_revision }: Schema['PaymentOption']) => api('createOrder', {
      header: { 'Idempotency-Key': operation },
      body: { product_id, product_revision, method },
    }),
    onSuccess: order => location.assign('/checkout/' + order.id),
    gcTime: 0,
  })
  const money = (value: Schema['Tender']) =>
    Intl.NumberFormat(i18n.language, { style: 'currency', currency: value.currency })
      .format(Number(value.minor_units) / 10 ** value.scale)
  if (options.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  return (
    <section className="panel mx-auto grid max-w-md gap-4">
      <h1 className="page-title">{t('buy')}</h1>
      {options.isError && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
      {options.data?.methods.length === 0 && <Notice kind="info" title={t('empty')} />}
      {options.data?.methods.map(offer => (
        <article key={offer.method + '/' + offer.product_id} className="grid gap-2 rounded-xl border p-4">
          <h2 className="font-semibold break-words">{offer.title}</h2>
          <p>{t('credit', { amount: money(offer.credit) })}</p>
          {offer.bonus_minor !== '0' && <p>{t('bonus', { amount: money({ ...offer.credit, minor_units: offer.bonus_minor }) })}</p>}
          <p className="text-sm">{t('terms', { minutes: offer.timeout_minutes, fee: offer.fee_bps / 100 })}</p>
          <Button intent="secondary" disabled={place.isPending}
            label={offer.method + ' · ' + money(offer.total)} onClick={() => place.mutate(offer)} />
        </article>
      ))}
      {place.isError && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
    </section>
  )
}

export function OrderDetails() {
  const { id } = useParams()
  return <Navigate to={'/checkout/' + id} replace />
}

export function OrderList() {
  return null
}

export function RefundApplication() {
  return null
}
