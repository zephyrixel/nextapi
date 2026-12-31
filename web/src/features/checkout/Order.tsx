import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Button } from '@/shared/ui/Button'
import { canRequestRefund, Loading, Problem } from '../orders/public'
import { OrderDetails, OrderStatus, OrderSummary } from './OrderSummary'
import { CancelPayment, Payment } from './Payment'
import { useCheckout } from './useCheckout'

export function Order({ id }: { id: string }) {
  const { t } = useTranslation('checkout')
  const {
    order, error, isPending, isFetching, task, failure, hint, action, seconds, canConfirm, pay, cancel, verify,
  } = useCheckout(id)
  const busy = !!task || isFetching
  return <section className="mx-auto grid max-w-lg gap-4 pb-[max(1rem,env(safe-area-inset-bottom))]">
    <header className="flex flex-wrap items-center justify-between gap-2">
      <h1 className="page-title">{t('title')}</h1>
      <Link to="/wallet">{t('wallet')}</Link>
    </header>
    {isPending && <Loading />}
    {error && <Problem error={error} message={t('unavailable')} retry={verify} />}
    {order && <div className="panel grid min-w-0 gap-3 sm:gap-5">
      <OrderSummary order={order} seconds={seconds} />
      <div className="grid min-w-0 gap-2 border-t pt-2 sm:gap-4 sm:pt-4">
        <OrderStatus order={order} />
        {!error && <>
          {failure && <Problem error={failure.error} message={t('failure.' + failure.task)} focus />}
          {hint && <p className="text-muted-foreground">{t(hint)}</p>}
          {action && task !== 'cancel' &&
            <Payment action={action} pay={pay} disabled={busy} busy={task === 'pay'} />}
          <Button intent={action && action.kind !== 'qr_code' ? 'secondary' : 'primary'}
            disabled={busy} busy={task === 'confirm' || (!task && isFetching)}
            label={t(canConfirm ? 'query' : 'refresh')} onClick={verify} />
        </>}
      </div>
      <OrderDetails order={order} />
      {action && <CancelPayment id={id} disabled={busy} busy={task === 'cancel'} cancel={cancel} />}
      {!error && order.status !== 'pending' && <nav className="flex flex-wrap justify-between gap-4 border-t pt-4">
        <Link to="/subscriptions">{t('subscriptions')}</Link>
        {canRequestRefund(order) && <Link to={'/orders/' + order.id + '/refund'}>{t('refund')}</Link>}
      </nav>}
    </div>}
  </section>
}
