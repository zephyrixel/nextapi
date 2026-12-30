import { useTranslation } from 'react-i18next'
import { Link, Navigate, useParams } from 'react-router'
import { Notice } from '@/shared/ui/Notice'
import { validId } from './order'
import { Refund } from './Refund'

export { Products } from './Products'

export function OrderList() {
  const { t } = useTranslation('orders')
  return <section className="mx-auto grid max-w-xl gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <p className="text-muted-foreground">{t('noList')}</p>
    <nav className="flex flex-wrap gap-4">
      <Link to="/purchase">{t('buy')}</Link>
      <Link to="/wallet">{t('wallet')}</Link>
    </nav>
  </section>
}

function MissingOrder() {
  const { t } = useTranslation('orders')
  return <section className="mx-auto grid max-w-xl gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <Notice kind="warning" title={t('missing')} />
    <Link to="/purchase">{t('buy')}</Link>
  </section>
}

export function OrderDetails() {
  const { id } = useParams()
  return validId(id) ? <Navigate to={'/checkout/' + id} replace /> : <MissingOrder />
}

export function RefundApplication() {
  const { id } = useParams()
  return validId(id) ? <Refund key={id} id={id} /> : <MissingOrder />
}
