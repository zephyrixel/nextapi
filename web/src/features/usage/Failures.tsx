import { useTranslation } from 'react-i18next'
import { useRead } from '../../api/useRead'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Failures() {
  const { t, i18n } = useTranslation('usage')
  const failures = useRead('userFailures', {})
  return <details className="panel min-w-0">
    <summary className="cursor-pointer font-semibold">{t('failures')}</summary>
    <RequestStatus state={failures} />
    {failures.data?.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
    <ul className="grid gap-2 pt-3">
      {failures.data?.map(row => <li key={row.call_id} className="flex flex-wrap justify-between gap-2 border-t border-subtle pt-2">
        <span>#{row.call_id} · {t('failure.' + row.category)}</span>
        <span>{row.duration_ms} ms · {new Date(row.at).toLocaleString(i18n.language)}</span>
      </li>)}
    </ul>
  </details>
}
