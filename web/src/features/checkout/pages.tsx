import { useTranslation } from 'react-i18next'
import { useParams, useSearchParams } from 'react-router'
import { Notice } from '../../shared/ui/Notice'
import { Order } from './Order'

function OrderPage({ id }: { id: string | null | undefined }) {
  const { t } = useTranslation('checkout')
  if (!id || !/^[1-9]\d*$/.test(id)) return <Notice kind="danger" title={t('unavailable')} />
  return <Order key={id} id={id} />
}

export function Checkout() {
  return <OrderPage id={useParams().id} />
}

export function CheckoutReturn() {
  const [query] = useSearchParams()
  return <OrderPage id={query.get('order_id')} />
}
