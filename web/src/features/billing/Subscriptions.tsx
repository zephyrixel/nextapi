import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Params, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'
import { Plan } from '../subscriptions/Plans'

export function SubscriptionManagement() {
  const { t } = useTranslation('subscriptions')
  const [query, setQuery] = useState<Params<'adminSubscriptions'>['query']>({})
  const plans = useRead('adminSubscriptions', { query: query ?? {} })
  const next = plans.data?.next_cursor
  const change = useMutation({
    mutationFn: (plan: Schema['Subscription']) => api('setSubscription', {
      path: { id: plan.id }, header: { 'Idempotency-Key': crypto.randomUUID() },
      body: { revision: plan.revision, revoked: !plan.revoked },
    }),
    onSettled: () => plans.refetch(),
  })
  return <section className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('manage')}</h1>
    <form className="panel grid gap-3 sm:grid-cols-3 sm:items-end" onSubmit={event => {
      event.preventDefault()
      const data = new FormData(event.currentTarget)
      setQuery(Object.fromEntries([...data].filter(([,v]) => !!v)))
      change.reset()
    }}>
      {(['user_id','group_id'] as const).map(name => <Field label={t(name)} key={name}
        control={<input className="control" name={name} inputMode="numeric" pattern="[0-9]+" />} />)}
      <Button label={t('filter')} type="submit" intent="primary" busy={plans.isFetching} />
    </form>
    <RequestStatus state={plans} />
    <RequestStatus state={change} />
    {plans.data?.items.map(plan => <Plan plan={plan} key={plan.id}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span>{t('user_id')} #{plan.user_id} · {t('plan')} #{plan.id}</span>
        <Button label={t(plan.revoked ? 'restore' : 'revoke')} intent="secondary" disabled={change.isPending}
          onClick={() => { if (confirm(t(plan.revoked ? 'confirmRestore' : 'confirmRevoke'))) change.mutate(plan) }} />
      </div>
    </Plan>)}
    {!plans.data?.items.length && plans.isSuccess && <p>{t('empty', { ns: 'app' })}</p>}
    {next && <Button intent="secondary" label={t('more')}
      onClick={() => setQuery({ ...query, cursor: next })} />}
  </section>
}
