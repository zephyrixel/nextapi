import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

import { Activity } from './Activity'

export function Operations() {
  const { t } = useTranslation('ops')
  const queries = useQueryClient()
  const ingress = useQuery({
    queryKey: ['getIngress'],
    queryFn: ({ signal }) => api('getIngress', {}, signal),
    gcTime: 0,
  })
  return (
    <div className="mx-auto grid max-w-4xl gap-5">
    <section className="panel grid gap-5">
      <h1 className="page-title">{t('ingress')}</h1>
      {ingress.isPending && <p role="status">{t('loading', { ns: 'app' })}</p>}
      {ingress.isError && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
      {ingress.isSuccess && <>
        <p role="status">{t(ingress.data.ready ? 'ready' : 'unavailable')}</p>
        <p>{t('summary')}</p>
        <dl className="grid grid-cols-2 gap-4 sm:grid-cols-4">
          {(['unauthorized', 'forbidden', 'throttled', 'other'] as const).map(key => (
            <div key={key}>
              <dt className="text-sm text-secondary">{t(key)}</dt>
              <dd className="text-xl font-semibold tabular-nums [overflow-wrap:anywhere]">{ingress.data[key].toLocaleString()}</dd>
            </div>
          ))}
        </dl>
      </>}
      <Button intent="secondary" label={t('refresh')} busy={ingress.isFetching} onClick={() => {
        void ingress.refetch()
        void queries.invalidateQueries({ queryKey: ['getOperations'] })
      }} />
      <nav className="flex flex-wrap gap-x-5 gap-y-3 text-action underline">
        <Link to="/admin/billing">{t('finance')}</Link>
        <Link to="/admin/usage">{t('traffic')}</Link>
        <Link to="/admin/alerts">{t('alerts')}</Link>
        <Link to="/admin/monitor">{t('monitor')}</Link>
        <Link to="/admin/subscriptions">{t('subscriptions')}</Link>
        <Link to="/admin/vouchers">{t('vouchers')}</Link>
        <Link to="/admin/pricing">{t('pricing')}</Link>
        <Link to="/admin/groups">{t('groups')}</Link>
        <Link to="/admin/settings/notifications">{t('settings')}</Link>
      <Link className="text-action underline" to="/admin/audit">{t('audit')}</Link>
      <Link className="text-action underline" to="/admin/users">{t('users')}</Link>
      </nav>
    </section>
    <Activity />
    </div>
  )
}
