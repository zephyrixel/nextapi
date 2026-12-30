import { useTranslation } from 'react-i18next'
import { Link, Navigate, useLocation, useParams, useSearchParams } from 'react-router'
import { Notice } from '@/shared/ui/Notice'
import { validId } from '../orders/public'
import { Order } from './Order'

function MissingOrder() {
  const { t } = useTranslation('checkout')
  const { search, hash, pathname } = useLocation()
  if (search || hash) return <Navigate replace to={pathname} />
  return <section className="mx-auto grid max-w-lg gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <Notice kind="warning" title={t('missing')} />
    <Link to="/wallet">{t('wallet')}</Link>
  </section>
}

export function Checkout() {
  const { id } = useParams()
  const { search, hash } = useLocation()
  if (!validId(id)) return <MissingOrder />
  if (search || hash) return <Navigate replace to={'/checkout/' + id} />
  return <Order key={id} id={id} />
}

export function CheckoutReturn() {
  const [query] = useSearchParams()
  const ids = query.getAll('order_id')
  return ids.length === 1 && validId(ids[0])
    ? <Navigate replace to={'/checkout/' + ids[0]} />
    : <MissingOrder />
}
