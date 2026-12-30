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
    mutationFn: (method: Schema['PaymentMethod']) => api('createOrder', {
      header: { 'Idempotency-Key': operation },
      body: { product_id: 'balance', product_revision: '1', method },
    }),
    onSuccess: order => location.assign('/checkout/' + order.id),
    gcTime: 0,
  })
  if (options.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  return (
    <section className="panel mx-auto grid max-w-md gap-4">
      <h1 className="page-title">{t('buy')}</h1>
      {!options.data?.methods.length && <Notice kind="info" title={t('empty')} />}
      {options.data?.methods.map(({ method, total }) => {
        const amount = Intl.NumberFormat(i18n.language, { style: 'currency', currency: total.currency })
          .format(Number(total.minor_units) / 10 ** total.scale)
        return <Button key={method} intent="secondary" disabled={place.isPending}
          label={method + ' · ' + amount} onClick={() => place.mutate(method)} />
      })}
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
