import { useTranslation } from 'react-i18next'
import type { Schema } from '../../api/http'

export function AccountHealth({ status }: { status: Schema['AuthorizationStatus'] }) {
  const { t } = useTranslation('accounts')
  const { health, pauses } = status
  return (
    <div className="grid gap-2 border-t border-subtle pt-3" role="status">
      <p className="font-medium">{health.status}</p>
      <dl className="flex flex-wrap gap-x-6 gap-y-2 text-sm">
        {health.checked_at && <div>
          <dt className="text-secondary">{t('checked')}</dt>
          <dd><time dateTime={health.checked_at}>{new Date(health.checked_at).toLocaleString()}</time></dd>
        </div>}
        <div>
          <dt className="text-secondary">{t('expires')}</dt>
          <dd><time dateTime={health.expires_at}>{new Date(health.expires_at).toLocaleString()}</time></dd>
        </div>
      </dl>
      {pauses.map(pause => (
        <p key={pause.model}>{pause.model} · {pause.reason} · {pause.retry_at
          ? t('retryAt', { time: new Date(pause.retry_at).toLocaleString() })
          : t('reconnect')}</p>
      ))}
    </div>
  )
}
