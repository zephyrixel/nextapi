import { useTranslation } from 'react-i18next'
import type { Schema } from '../../api/http'

type Bucket = Schema['Bucket']

function Bars({ rows }: { rows: Bucket[] }) {
  const { t } = useTranslation('app')
  const max = Math.max(1, ...rows.map(row => row.calls))
  return <ul className="grid gap-3">
    {rows.map(row => <li key={row.day ?? row.model} className="grid gap-1">
      <div className="flex flex-wrap items-baseline justify-between gap-2 text-sm">
        <span className="break-all">{row.day ?? row.model}</span>
        <span className="tabular-nums text-secondary">{t('callsCount', { count: row.calls })} · {row.charge_usd} USD</span>
      </div>
      <div aria-hidden className="h-2 overflow-hidden rounded-full bg-canvas">
        <div className="h-full rounded-full bg-action" style={{ width: (100 * row.calls / max) + '%' }} />
      </div>
    </li>)}
  </ul>
}

export function Summary({ usage, time }: { usage: Bucket[]; time: string }) {
  const { t, i18n } = useTranslation('app')
  const all = usage.find(row => !row.model && !row.day)
  if (!all) return null
  return <section className="panel grid min-w-0 gap-5">
    <div className="flex flex-wrap items-baseline justify-between gap-2">
      <h2 className="text-lg font-semibold">{t('lastSeven')}</h2>
      <time className="text-sm text-secondary" dateTime={time}>{new Date(time).toLocaleString(i18n.language)}</time>
    </div>
    <dl className="grid grid-cols-2 gap-4 md:grid-cols-3">
      {(['calls', 'settled', 'released', 'reviews', 'tokens', 'charge_usd'] as const).map(key =>
        <div key={key} className="min-w-0">
          <dt className="text-sm text-secondary">{t(key)}</dt>
          <dd className="break-all text-xl font-semibold tabular-nums">{all[key]}</dd>
        </div>)}
    </dl>
    {all.calls > 0 && <div className="grid min-w-0 gap-6 md:grid-cols-2">
      <div className="grid min-w-0 content-start gap-3">
        <h3 className="font-medium">{t('byDay')}</h3>
        <Bars rows={usage.filter(row => row.day)} />
      </div>
      <div className="grid min-w-0 content-start gap-3">
        <h3 className="font-medium">{t('byModel')}</h3>
        <Bars rows={usage.filter(row => row.model)} />
      </div>
    </div>}
  </section>
}
