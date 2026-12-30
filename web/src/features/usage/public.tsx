import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

interface Usage {
  as_of: string
  settled_calls: number
  amount: string
  currency: string
  group_rpm: number
  price_factor: string
  timezone: string
  limits: { period: string; remaining: string; ceiling: string; ends_at: string | null }[]
}

export function SelfCheck() {
  const { t, i18n } = useTranslation('usage')
  const check = useMutation({
    gcTime: 0,
    mutationFn: async (field: HTMLInputElement): Promise<Usage> => {
      const headers = new Headers({ 'x-api-key': field.value.trim() })
      field.value = ''
      const response = await fetch('/v1/usage', { headers, credentials: 'omit', cache: 'no-store', redirect: 'error' })
      if (!response.ok) throw new Error('unavailable')
      return response.json()
    },
  })
  const usage = check.data
  return <section className="panel mx-auto grid max-w-lg gap-4">
    <h1 className="page-title">{t('selfCheck')}</h1>
    <form className="grid gap-3" onSubmit={e => {
      e.preventDefault()
      const field = e.currentTarget.elements.namedItem('credential')
      if (field instanceof HTMLInputElement) check.mutate(field)
    }}>
      <Field label={t('credential')} hint={t('localOnly')} control={
        <input name="credential" type="password" autoComplete="off" className="control" required
          onInput={() => check.reset()} disabled={check.isPending} />
      } />
      <Button type="submit" intent="primary" busy={check.isPending} label={t('check')} />
    </form>
    <RequestStatus state={check} />
    {usage && <div className="grid gap-2 break-words tabular-nums" role="status">
      <time>{new Date(usage.as_of).toLocaleString(i18n.language)}</time>
      <p>{t('today')} ({usage.timezone}) · {usage.settled_calls} · {usage.amount} {usage.currency}</p>
      <p>{usage.group_rpm || '∞'} RPM · ×{usage.price_factor}</p>
      {usage.limits.map(limit => <p key={limit.period}>
        {limit.period} · {t('left')} {limit.remaining} / {limit.ceiling}
        {limit.ends_at && ' · ' + new Date(limit.ends_at).toLocaleString(i18n.language)}
      </p>)}
    </div>}
    <Link className="text-action underline" to="/home">{t('home')}</Link>
  </section>
}
