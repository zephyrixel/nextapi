import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link, useLocation } from 'react-router'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import { RequestStatus } from '@/shared/ui/RequestStatus'

function FailureDetail({ id }: { id: string }) {
  const { t, i18n } = useTranslation('usage')
  const { search } = useLocation()
  const query = useRead('myFailure', { path: { id } })
  if (!query.isSuccess) return <>
    <RequestStatus state={query} />
    {query.isError && <Button intent="secondary" label={t('retry')} onClick={() => void query.refetch()} />}
  </>
  const row = query.data
  return <>
    <time dateTime={row.at}>{formatInstant(row.at, i18n.language)}</time>
    <p>{t('failure.' + row.category, { defaultValue: t('unknown') })} · {row.duration_ms} ms</p>
    <Link className="underline" to={'/calls/' + encodeURIComponent(row.call_id)} state={{ from: '/usage' + search }}>
      {t('details')}
    </Link>
  </>
}

export function Failures() {
  const { t, i18n } = useTranslation('usage')
  const failures = useRead('userFailures', {})
  const [selected, setSelected] = useState('')
  return <section className="panel grid gap-3">
    <h2 className="text-lg font-semibold">{t('failures')}</h2>
    <RequestStatus state={failures} />
    {failures.isError && <Button intent="secondary" label={t('retry')} onClick={() => void failures.refetch()} />}
    {failures.isSuccess && !failures.data.length && <p>{t('app:empty')}</p>}
    {failures.isSuccess && <ul className="divide-y">
      {failures.data.map(row => <li key={row.call_id} className="flex flex-wrap items-center justify-between gap-2 py-2">
        <button className="min-h-row text-left underline underline-offset-4" type="button"
          aria-haspopup="dialog" onClick={() => setSelected(row.call_id)}>
          #{row.call_id} · {t('failure.' + row.category, { defaultValue: t('unknown') })}
        </button>
        <span className="text-sm tabular-nums">{row.duration_ms} ms · <time dateTime={row.at}>{formatInstant(row.at, i18n.language)}</time></span>
      </li>)}
    </ul>}
    <Dialog open={!!selected} onOpenChange={open => { if (!open) setSelected('') }}
      title={t('failureDetail')} description={'#' + selected}>
      {selected && <FailureDetail id={selected} />}
    </Dialog>
  </section>
}
