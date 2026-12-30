import { useTranslation } from 'react-i18next'
import { useRead } from '../../api/useRead'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Inbox() {
  const { t, i18n } = useTranslation('usage')
  const inbox = useRead('inbox', {})
  const availability = useRead('availability', {})
  return <section className="panel grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('inbox')}</h2>
    <RequestStatus state={inbox} />
    {inbox.data?.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
    {inbox.data?.slice(0,10).map(item => <p key={item.id}>
      {t(item.kind)} · #{item.resource_id} · {new Date(item.created_at).toLocaleDateString(i18n.language)}
    </p>)}
    <details>
      <summary className="cursor-pointer text-action">{t('availability')}</summary>
      <RequestStatus state={availability} />
      {!availability.data?.length && <p>{t('unknown')}</p>}
      <ul className="grid max-h-64 gap-2 overflow-auto">
        {availability.data?.map(s => <li key={s.group_id + s.at} className="border-t border-subtle py-2 text-sm">
          #{s.group_id} · {new Date(s.at).toLocaleString(i18n.language)} {s.stale && t('past')}
          <p>{t('healthy')} {s.healthy} · {t('failed')} {s.failed} · {t('unknown')} {s.unknown}</p>
        </li>)}
      </ul>
    </details>
  </section>
}
