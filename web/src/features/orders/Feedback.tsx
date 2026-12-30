import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import { Skeleton } from '@/shared/ui/primitives/skeleton'
import { BillingError } from './queries'
import type { useBillingCommand } from './useBillingCommand'

export function Loading() {
  const { t } = useTranslation('app')
  return <div role="status" className="grid gap-2">
    <span className="text-sm text-muted-foreground">{t('loading')}</span>
    <Skeleton className="h-16 rounded-panel" />
  </div>
}

type ProblemProps = {
  error: Error
  message?: string
  retry?: () => void
  focus?: boolean
}

export function Problem({ error, message, retry, focus }: ProblemProps) {
  const { t } = useTranslation('orders')
  const summary = useRef<HTMLDivElement>(null)
  useEffect(() => { if (focus) summary.current?.focus() }, [error, focus])
  const issue = error instanceof BillingError ? error.issue : undefined
  const code = issue?.code
  const detail = code === 'rate_limited' && issue?.retry_after_ms
    ? t('retryAfter', { seconds: Math.ceil(issue.retry_after_ms / 1000) })
    : message ?? t(error instanceof BillingError && error.inaccessible ? 'inaccessible' : 'unavailable')
  return <div className="grid gap-1" ref={summary} tabIndex={-1}>
    <Notice kind="danger" title={detail} action={retry &&
      <Button intent="secondary" label={t('retry')} onClick={retry} />} />
    {issue?.request_id && <p className="text-sm text-muted-foreground">
      {t('requestId')} <code className="select-all">{issue.request_id}</code>
    </p>}
  </div>
}

export function CommandFeedback({ command: { state, check }, message }: {
  command: ReturnType<typeof useBillingCommand>
  message?: string
}) {
  const { t } = useTranslation('orders')
  switch (state.kind) {
    case 'rejected': return <Problem error={state.error} message={message ?? t('rejected')} focus />
    case 'checking': return <p role="status">{t('checking')}</p>
    case 'unknown': return <div className="grid gap-2">
      <Notice kind="warning" title={t('unknownResult')} action={
        <Button intent="secondary" label={t('checkResult')} onClick={check} />
      } />
      <p className="text-sm">{t('operationId')} <code className="select-all">{state.key}</code></p>
    </div>
    default: return null
  }
}
