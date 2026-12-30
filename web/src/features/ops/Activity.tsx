import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { Notice } from '../../shared/ui/Notice'
import { Summary } from '../usage/Summary'

export function Activity() {
  const { t, i18n } = useTranslation('ops')
  const data = useQuery({
    queryKey: ['getOperations'], queryFn: ({ signal }) => api('getOperations', {}, signal), gcTime: 0,
  })
  if (data.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (!data.data) return <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />
  const { as_of, usage, accounts, cashflow } = data.data
  return <>
    <Summary time={as_of} usage={usage} />
    <section className="panel grid min-w-0 gap-4">
      <h2 className="text-lg font-semibold">{t('providers')}</h2>
      {!accounts.length && <p>{t('empty', { ns: 'app' })}</p>}
      {accounts.map(row => <article key={row.id} className="grid gap-2 border-t border-subtle py-2">
        <h3 className="font-semibold break-all">{row.name} · {row.health ?? t('unknown')}</h3>
        <p className="text-sm text-secondary">{t('checked')} · {row.checked_at ?
          new Date(row.checked_at).toLocaleString(i18n.language) : '—'}</p>
        <dl className="grid grid-cols-2 gap-3 sm:grid-cols-3">
          <div><dt>{t('occupancy')}</dt><dd>{row.active} / {row.capacity}</dd></div>
          {(['attempts', 'rejected', 'unknown', 'tokens', 'p95_ms'] as const).map(key =>
            <div key={key}><dt>{t(key)}</dt><dd className="break-all tabular-nums">{row[key] ?? '—'}</dd></div>)}
        </dl>
      </article>)}
    </section>
    <section className="panel grid gap-3">
      <h2 className="text-lg font-semibold">{t('cashflow')}</h2>
      {!cashflow.length && <p>{t('empty', { ns: 'app' })}</p>}
      {cashflow.map(row => <p key={row.currency} className="break-words">{t('totals', {
        currency: row.currency, count: row.paid, received: row.received_minor, returned: row.refunded_minor,
      })}</p>)}
    </section>
  </>
}
