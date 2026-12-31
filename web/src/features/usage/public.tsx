import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link } from 'react-router'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { checkUsage } from './selfCheck'

export function SelfCheck() {
  const { t, i18n } = useTranslation('usage')
  const [usage, setUsage] = useState<Awaited<ReturnType<typeof checkUsage>>>()
  const [state, setState] = useState<'ready' | 'loading' | 'failed'>('ready')
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])
  const format = (value: string) => formatInstant(value, i18n.language, 'UTC')
  return <section className="panel mx-auto grid max-w-xl gap-4">
    <h1 className="page-title">{t('selfCheck')}</h1>
    <form autoComplete="off" className="grid gap-3" onSubmit={async event => {
      event.preventDefault()
      const field = event.currentTarget.elements.namedItem('credential')
      if (request.current || !(field instanceof HTMLInputElement)) return
      const controller = new AbortController()
      request.current = controller
      setState('loading')
      setUsage(undefined)
      try {
        const result = await checkUsage(field, controller.signal)
        if (!controller.signal.aborted) {
          setUsage(result)
          setState('ready')
        }
      } catch {
        if (!controller.signal.aborted) setState('failed')
      } finally {
        request.current = null
      }
    }}>
      <Field label={t('credential')} hint={t('localOnly')} control={
        <Input name="credential" type="password" autoComplete="off" required disabled={state === 'loading'}
          onInput={() => { setUsage(undefined); setState('ready') }} />
      } />
      <Button type="submit" intent="primary" busy={state === 'loading'} label={t('check')} />
    </form>
    {state === 'failed' && <p role="alert" className="text-destructive">{t('checkFailed')}</p>}
    {usage && <div className="grid gap-3 border-t pt-4 tabular-nums">
      <h2 className="text-lg font-semibold" role="status">{t('today')} · {usage.amount} {usage.currency}</h2>
      <p className="text-sm text-muted-foreground">{format(usage.since)} — {t('asOf')} {format(usage.as_of)}</p>
      <p>{t('app:callsCount', { count: usage.settled_calls })} · {usage.group_rpm || '∞'} RPM · ×{usage.price_factor}</p>
      <h3 className="font-medium">{t('limits')} ({usage.currency})</h3>
      {usage.limits.length === 0 && <p>{t('app:empty')}</p>}
      {usage.limits.map(limit => <div className="grid gap-1 border-t pt-2 text-sm" key={limit.period}>
        <strong>{t('period.' + limit.period, { defaultValue: limit.period })} · {t('left')} {limit.remaining} / {limit.ceiling}</strong>
        <p>{t('used')} {limit.used} · {t('held')} {limit.held}</p>
        <p>{t('resetAt')} · {limit.ends_at ? format(limit.ends_at) : t('noReset')}</p>
      </div>)}
      <Button intent="secondary" label={t('clearResult')} onClick={() => setUsage(undefined)} />
    </div>}
    <Link to="/home">{t('home')}</Link>
  </section>
}
