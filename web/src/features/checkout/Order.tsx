import { useMutation, useQuery } from '@tanstack/react-query'
import { QRCodeSVG } from 'qrcode.react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

async function openPayment(action: Schema['CheckoutAction']) {
  if (action.kind === 'redirect') {
    const url = new URL(action.url)
    const local = url.protocol === 'http:' && location.protocol === 'http:' &&
      ['127.0.0.1', '[::1]'].includes(url.hostname)
    if (url.username || url.password || (url.protocol !== 'https:' && !local)) throw new Error()
    location.assign(url)
  } else if (action.kind === 'component') {
    const intent = JSON.parse(action.reference)
    if (!intent.id || !intent.client_secret || !intent.currency) throw new Error()
    const { init } = await import('@airwallex/components-sdk')
    const env = intent.live ? 'prod' : 'demo'
    const { payments } = await init({ env, enabledElements: ['payments'] })
    if (!payments) throw new Error()
    payments.redirectToCheckout({
      env: intent.live ? 'prod' : 'sandbox', intent_id: intent.id, client_secret: intent.client_secret, currency: intent.currency,
      successUrl: location.href, failUrl: location.href, cancelUrl: location.href,
    })
  }
}

export function Order({ id }: { id: string }) {
  const { t, i18n } = useTranslation('checkout')
  const order = useQuery({
    queryKey: ['order', id],
    queryFn: ({ signal }) => api('getOrder', { path: { id } }, signal),
    gcTime: 0,
  })
  const pay = useMutation({ mutationFn: openPayment, gcTime: 0 })
  const check = useMutation({
    mutationFn: () => api('confirmOrder', { path: { id } }),
    onSuccess: () => order.refetch(),
    gcTime: 0,
  })
  if (order.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (!order.data) return <Notice kind="danger" title={t('unavailable')} />
  const { next_action: action, total, status } = order.data
  const amount = Intl.NumberFormat(i18n.language, { style: 'currency', currency: total.currency })
    .format(Number(total.minor_units) / 10 ** total.scale)
  return (
    <section className="panel mx-auto grid max-w-md gap-4">
      <h1 className="page-title">{t('title')} #{id}</h1>
      <p>{t('due')} <strong>{amount}</strong></p>
      <p role="status">{t('state')} · {status}</p>
      {action?.kind === 'qr_code' && <QRCodeSVG className="mx-auto" title={t('scan')} value={action.value} size={224} marginSize={4} />}
      {(action?.kind === 'redirect' || action?.kind === 'component') &&
        <Button intent="primary" label={t('pay')} busy={pay.isPending} onClick={() => pay.mutate(action)} />}
      {status !== 'paid' && status !== 'late' &&
        <Button intent="secondary" label={t('query')} busy={check.isPending} onClick={() => check.mutate()} />}
      {(pay.isError || check.isError) && <Notice kind="danger" title={t('unavailable')} />}
    </section>
  )
}
