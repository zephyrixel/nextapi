import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { RequestStatus } from '@/shared/ui/RequestStatus'

function Availability() {
  const { t, i18n } = useTranslation('usage')
  const availability = useRead('availability', {})
  return <>
    <RequestStatus state={availability} />
    {availability.isError && <Button label={t('retry')} intent="secondary" onClick={() => void availability.refetch()} />}
    {availability.isSuccess && !availability.data.length && <p>{t('unknown')}</p>}
    {availability.isSuccess && <ul className="grid max-h-64 gap-2 overflow-auto">
      {availability.data.map(sample => <li key={sample.group_id + sample.at} className="border-t py-2 text-sm">
        #{sample.group_id} · {formatInstant(sample.at, i18n.language)} {sample.stale && t('past')}
        <p>{t('healthy')} {sample.healthy} · {t('failed')} {sample.failed} · {t('unknown')} {sample.unknown}</p>
      </li>)}
    </ul>}
  </>
}

export function Inbox() {
  const { t, i18n } = useTranslation('usage')
  const inbox = useRead('inbox', {})
  const [show, setShow] = useState(false)
  return <section className="panel grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('inbox')}</h2>
    <RequestStatus state={inbox} />
    {inbox.isError && <Button label={t('retry')} intent="secondary" onClick={() => void inbox.refetch()} />}
    {inbox.isSuccess && !inbox.data.length && <p>{t('app:empty')}</p>}
    {inbox.isSuccess && <ul className="grid max-h-64 gap-2 overflow-auto text-sm">
      {inbox.data.map(item => <li key={item.id}>
        {t(item.kind, { defaultValue: t('unknown') })} · #{item.resource_id} · {formatInstant(item.created_at, i18n.language)}
      </li>)}
    </ul>}
    <details onToggle={e => setShow(e.currentTarget.open)}>
      <summary className="min-h-row cursor-pointer">{t('availability')}</summary>
      {show && <Availability />}
    </details>
  </section>
}
