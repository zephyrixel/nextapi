import { useTranslation } from 'react-i18next'
import { PageHeader } from '@/features/ops/admin'

export { BillingOverview } from './Finance'
export { OrderManagement } from './Orders'
export { ReviewQueue } from './Reviews'
export { SubscriptionManagement } from './Subscriptions'
export { UserManagement } from './Users'

export function RefundApproval() {
  const { t } = useTranslation('billing')
  return <PageHeader description={t('refundUnavailable')} />
}
