import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Field } from '../../shared/ui/Field'
import { Button } from '../../shared/ui/Button'
import { ActionForm, intent } from './shared'

const methods = {
  simulated: 'Local', easypay: 'EasyPay', alipay: 'Alipay', wxpay_native: 'WeChat Pay Native',
  wxpay_jsapi: 'WeChat Pay JSAPI', stripe: 'Stripe', airwallex: 'Airwallex',
} satisfies Record<Schema['PaymentMethod'], string>

export function Checkout({ owner }: { owner: string }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  // Keep the order locator, creation intent and any unresolved payment.
  // A reload must never initiate a payment or generate a new operation.
  const key = 'checkout.' + owner
  const [id, setId] = useState(() => sessionStorage.getItem(key))
  const [pending, setPending] = useState(() => sessionStorage.getItem(key + '.method'))
  const checkingKey = key + '.checking'
  const [checking, setChecking] = useState(() => !!id && sessionStorage.getItem(checkingKey) === id)
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState(false)
  const queryKey = ['order', owner, id]
  const order = useQuery({
    queryKey, enabled: !!id,
    queryFn: ({ signal }) => api('getOrder', { path: { id: id! } }, signal),
  })

  async function finish(action: 'pay' | 'check' | 'cancel') {
    if (!id || busy) return
    setBusy(true)
    setFailed(false)
    try {
      const path = { id }
      // A dropped response can hide a committed receipt. Across reloads,
      // only query the original order until the provider's state is known.
      if (action === 'pay') {
        sessionStorage.setItem(checkingKey, id)
        setChecking(true)
        await api('simulateNotice', { path })
      }
      const result = action === 'cancel' ? await api('cancelOrder', { path }) : await api('confirmOrder', { path })
      cache.setQueryData(queryKey, result)
      sessionStorage.removeItem(checkingKey)
      setChecking(false)
    } catch {
      const fresh = await order.refetch()
      setFailed(!fresh.data || fresh.data.status === 'pending')
    } finally {
      await cache.invalidateQueries({ queryKey: ['wallet', owner] })
      setBusy(false)
    }
  }

  if (!id) return (
    <ActionForm label={pending ? t('resumeOrder') : t('fund')} submit={async data => {
      const method = (pending ?? data.get('method')) as Schema['PaymentMethod']
      const operation = sessionStorage.getItem(key + '.operation') ?? intent()['Idempotency-Key']
      sessionStorage.setItem(key + '.operation', operation)
      sessionStorage.setItem(key + '.method', method)
      setPending(method)
      const created = await api('createOrder', {
        header: { 'Idempotency-Key': operation }, body: { product_id: 'balance', product_revision: '1', method },
      })
      sessionStorage.setItem(key, created.id)
      sessionStorage.removeItem(key + '.operation')
      sessionStorage.removeItem(key + '.method')
      cache.setQueryData(['order', owner, created.id], created)
      setPending(null)
      setId(created.id)
    }}>
      <Field label={t('method')} control={
        <select className="control" name="method" defaultValue={pending ?? 'simulated'} disabled={!!pending}>
          {Object.entries(methods).map(([value, name]) => <option key={value} value={value}>{name}</option>)}
        </select>
      } />
    </ActionForm>
  )
  if (!order.data) return order.isError
    ? <Button label={t('retry')} intent="secondary" onClick={() => void order.refetch()} />
    : <p role="status">{t('app:loading')}</p>
  const { status, total } = order.data
  const digits = total.minor_units.padStart(total.scale + 1, '0')
  const amount = total.scale ? digits.slice(0, -total.scale) + '.' + digits.slice(-total.scale) : digits
  return (
    <>
      <p role="status">{t('order')} #{id} · {t(status)} · {amount} {total.currency}</p>
      {failed && status === 'pending' && <p role="alert">{t(checking ? 'paymentUnknown' : 'unknown')}</p>}
      {status === 'pending' && checking ? (
        <Button label={t('checkPayment')} intent="primary" busy={busy} onClick={() => void finish('check')} />
      ) : status === 'pending' ? (
        <div className="flex flex-wrap gap-2">
          <Button label={t('confirm')} intent="primary" busy={busy} onClick={() => void finish('pay')} />
          <Button label={t('cancelOrder')} intent="secondary" disabled={busy} onClick={() => void finish('cancel')} />
        </div>
      ) : (
        <Button label={t('newOrder')} intent="secondary" onClick={() => {
          sessionStorage.removeItem(key)
          sessionStorage.removeItem(checkingKey)
          setChecking(false)
          setFailed(false)
          setId(null)
        }} />
      )}
    </>
  )
}
