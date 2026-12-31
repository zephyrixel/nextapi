import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import type { Schema } from '@/api/http'
import { Command, scalarParams } from '@/features/ops/admin'

export function AccountHealth({ status, id }: { id: string; status: Schema['AuthorizationStatus'] }) {
  const { t, i18n } = useTranslation('accounts')
  const { health, pauses } = status
  return (
    <div className="grid gap-2 border-t pt-3">
      <p role="status" className="font-medium">{health.status}</p>
      <dl className="flex flex-wrap gap-x-6 gap-y-2 text-sm">
        {health.checked_at && <div>
          <dt className="text-muted-foreground">{t('checked')}</dt>
          <dd><time dateTime={health.checked_at}>{formatInstant(health.checked_at, i18n.language)}</time></dd>
        </div>}
        <div>
          <dt className="text-muted-foreground">{t('expires')}</dt>
          <dd><time dateTime={health.expires_at}>{formatInstant(health.expires_at, i18n.language)}</time></dd>
        </div>
      </dl>
      {pauses.map(pause => (
        <div className="grid gap-2" key={pause.model}><p>{pause.model} · {pause.reason} · {pause.retry_at
          ? t('retryAt', { time: formatInstant(pause.retry_at, i18n.language) })
          : t('reconnect')}</p>
          <Command op="clearModelLimit" action="clear_limit" label={t('clearLimit')} confirm={t('clearLimit') + ' · ' + pause.model}
            invalidate={['authorizationStatus', 'accountMonitor']}
            params={(_, header) => scalarParams('clearModelLimit', { header, path: { id }, body: pause.model })} />
        </div>
      ))}
    </div>
  )
}
