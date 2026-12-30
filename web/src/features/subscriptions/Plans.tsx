import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import type { Schema } from '@/api/http'
import { StatusText } from '@/shared/ui/StatusText'
import { Amount, Instant, Pager, ReadStatus } from './Details'
import { useBenefits, useCursor } from './queries'

function UsageWindow({ window, zone }: { window: Schema['SubscriptionWindow']; zone: string }) {
  const { t } = useTranslation('subscriptions')
  const { dimension, from, to } = window
  const known = ['daily', 'weekly', 'monthly'].includes(dimension)
  return <section className="grid min-w-0 gap-2 border-t pt-3">
    <h3 className="font-medium">{known ? t(dimension) : t('otherWindow', { dimension })}</h3>
    <p className="text-sm text-muted-foreground">
      <Instant value={from} zone={zone} /> – <Instant value={to} zone={zone} />
    </p>
    <dl className="grid gap-1 text-sm">
      {(['limit', 'used', 'held'] as const).map(key => <div key={key}
        className="flex min-h-row flex-wrap items-center justify-between gap-2">
        <dt className="text-muted-foreground">{t(key)}</dt>
        <dd className="text-right"><Amount {...window[key]} /></dd>
      </div>)}
    </dl>
  </section>
}

export function Plan({ plan, asOf, children }: {
  plan: Schema['Subscription']
  asOf?: string
  children?: ReactNode
}) {
  const { t } = useTranslation('subscriptions')
  const end = Date.parse(plan.valid_until)
  const now = asOf ? Date.parse(asOf) : Date.now()
  const state = plan.revoked ? 'revoked' : !Number.isFinite(end - now) ? 'unknown' : end > now ? 'active' : 'expired'
  return <article className="panel grid min-w-0 content-start gap-4">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h2 className="text-lg font-semibold">{t('group')} <code>#{plan.group_id}</code></h2>
      <StatusText kind={state === 'active' ? 'success' : 'warning'} label={t(state)} />
    </div>
    <dl className="grid gap-2 [&>div]:flex [&>div]:flex-wrap [&>div]:justify-between [&>div]:gap-2 [&_dt]:text-muted-foreground">
      <div><dt>{t('expires')}</dt><dd><Instant value={plan.valid_until} zone={plan.timezone} /></dd></div>
      <div><dt>{t('timezone')}</dt><dd>{plan.timezone}</dd></div>
    </dl>
    {plan.windows.map(window => <UsageWindow key={window.dimension + window.from} window={window} zone={plan.timezone} />)}
    {!plan.windows.length && <p className="text-muted-foreground">{t('noWindows')}</p>}
    {children}
  </article>
}

export function SubscriptionList() {
  const { t } = useTranslation('subscriptions')
  const cursor = useCursor()
  const { data, status } = useBenefits('listSubscriptions', { query: cursor.query })
  return <section className="grid min-w-0 gap-4">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div className="grid gap-1">
        <h1 ref={cursor.heading} tabIndex={-1} className="page-title">{t('title')}</h1>
        <ReadStatus status={status} asOf={data?.as_of} />
      </div>
      <Link to="/redeem">{t('redeem')}</Link>
    </header>
    {data && (!data.items.length ? <p className="panel">{t('noPlans')}</p> :
      <div className="grid min-w-0 items-start gap-4 md:grid-cols-2 2xl:grid-cols-3">
        {data.items.map(plan => <Plan key={plan.id} plan={plan} asOf={data.as_of} />)}
      </div>)}
    <Pager cursor={cursor} next={data?.next_cursor} />
  </section>
}
