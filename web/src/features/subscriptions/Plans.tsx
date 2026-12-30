import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import type { Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Plan({ plan, children }: { plan: Schema['Subscription']; children?: ReactNode }) {
  const { t, i18n } = useTranslation('subscriptions')
  const date = (value: string) => new Date(value).toLocaleString(i18n.language)
  return <article className="panel grid min-w-0 gap-3 break-words">
    <h2 className="text-lg font-semibold">{t('group')} #{plan.group_id} · {t(plan.revoked ? 'revoked' : 'active')}</h2>
    <p>{t('expires')} · <time>{date(plan.valid_until)}</time> · {plan.timezone}</p>
    {plan.windows.map(w => <div className="grid gap-1 border-t border-subtle pt-2" key={w.dimension}>
      <span>{t(w.dimension)} · {date(w.from)} – {date(w.to)}</span>
      <p className="break-all tabular-nums">{t('used')} {w.used.amount} / {w.limit.amount} {w.limit.currency} · {t('held')} {w.held.amount}</p>
    </div>)}
    {children}
  </article>
}

export function SubscriptionList() {
  const { t } = useTranslation('subscriptions')
  const [cursor, setCursor] = useState<string>()
  const plans = useRead('listSubscriptions', { query: cursor ? { cursor } : {} })
  return <section className="grid gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <RequestStatus state={plans} />
    {plans.data?.items.map(plan => <Plan key={plan.id} plan={plan} />)}
    {!plans.data?.items.length && plans.isSuccess && <p>{t('empty', { ns: 'app' })}</p>}
    {plans.data?.next_cursor && <Button intent="secondary" label={t('more')} onClick={() => setCursor(plans.data?.next_cursor ?? undefined)} />}
    {cursor && <Button intent="secondary" label={t('first')} onClick={() => setCursor(undefined)} />}
    <Link className="text-action underline" to="/dashboard">{t('dashboard')}</Link>
  </section>
}
