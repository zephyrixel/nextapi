import { Order } from './Order'
import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Radio } from '../../shared/ui/Radio'
import { Notice } from '../../shared/ui/Notice'

const PaymentStep = lazy(() => import('./PaymentStep'))
const methods = ['card', 'wallet'] as const
export type Method = (typeof methods)[number]

export function Checkout() {
  const { t, i18n } = useTranslation('checkout')
  const [method, setMethod] = useState<Method>()
  const { id } = useParams()
  if (id && /^[1-9]\d*$/.test(id)) return <Order key={id} id={id} />
  if (id !== 'demo') return <Notice kind="danger" title={t('unavailable')} />
  const total = new Intl.NumberFormat(i18n.language, { style: 'currency', currency: 'USD' }).format(24)
  return (
    <section className="panel mx-auto grid max-w-lg gap-5">
      <h1 className="page-title">{t('title')}</h1>
      <div className="rounded-panel bg-canvas p-4">
        <h2 className="text-lg font-semibold">{t('plan')}</h2>
        <p className="mt-1 text-sm text-secondary">{t('benefit')}</p>
        <p className="mt-5 flex flex-wrap items-baseline justify-between gap-1 border-t border-subtle pt-3">
          {t('due')}
          <strong className="text-2xl tabular-nums">{total} USD</strong>
        </p>
      </div>
      <fieldset className="grid gap-2">
        <legend className="mb-2 font-medium">{t('choose')}</legend>
        {methods.map((item) => (
          <Radio
            key={item}
            label={t(item)}
            name="method"
            value={item}
            checked={method === item}
            onChange={() => setMethod(item)}
          />
        ))}
      </fieldset>
      {method && (
        <Suspense fallback={<p role="status">{t('loading', { ns: 'app' })}</p>}>
          <PaymentStep key={method} method={method} />
        </Suspense>
      )}
    </section>
  )
}

export function CheckoutReturn() {
  const { t } = useTranslation('checkout')
  return <Notice kind="info" title={t('unavailable')} />
}
