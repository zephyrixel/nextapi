import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import type { Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Skeleton } from '@/shared/ui/primitives/skeleton'
import { weekEnding } from './window'

type Bucket = Schema['Bucket']

export function Metrics({ total }: { total: Bucket | undefined }) {
  const { t } = useTranslation('usage')
  const wallet = useRead('getWallet', {})
  const funds = wallet.isSuccess ? wallet.data : undefined
  const balance = funds && funds.available + ' ' + funds.currency
  const metrics = [
    [t('wallet'), balance],
    [t('app:calls'), total?.calls],
    [t('app:settled'), total?.settled],
    [t('debit'), total && total.charge_usd + ' USD'],
  ] as const
  return <dl className="panel grid grid-cols-2 gap-4 tabular-nums lg:grid-cols-4">
    {metrics.map(([name, value], i) => <div key={name}
      className={String(value).length > 12 ? 'col-span-2 min-w-0 lg:col-span-1' : 'min-w-0'}>
      <dt className="text-sm text-muted-foreground">{i === 0 ? <Link to="/wallet">{name}</Link> : name}</dt>
      <dd className="mt-1 text-xl font-semibold md:text-2xl">
        {i === 0 && wallet.isPending ? <Skeleton className="h-8" /> : value ?? t('unknown')}
      </dd>
      {i === 0 && funds && <dd className="text-sm text-muted-foreground">{t('held')} · {funds.held} {funds.currency}</dd>}
      {i === 0 && wallet.isError && <dd><Button intent="secondary" label={t('retry')} onClick={() => void wallet.refetch()} /></dd>}
    </div>)}
  </dl>
}

function Breakdown({ rows }: { rows: Bucket[] }) {
  const { t } = useTranslation('usage')
  return <details>
    <summary className="min-h-row cursor-pointer text-sm underline underline-offset-4">{t('breakdown')}</summary>
    <table className="w-full text-right text-sm tabular-nums">
      <caption className="sr-only">{t('app:byDay')}</caption>
      <thead><tr>
        <th scope="col" className="text-left">UTC</th>
        <th scope="col">{t('app:calls')}</th>
        <th scope="col">{t('app:settled')}</th>
        <th scope="col">{t('debit')} (USD)</th>
      </tr></thead>
      <tbody>{rows.map(row => <tr key={row.day} className="h-row border-t">
        <th scope="row" className="text-left font-normal">{row.day}</th>
        <td>{row.calls}</td><td>{row.settled}</td><td>{row.charge_usd}</td>
      </tr>)}</tbody>
    </table>
  </details>
}

export function Summary({ usage, as_of }: Schema['Workspace']) {
  const { t, i18n } = useTranslation('usage')
  const compact = new Intl.NumberFormat(i18n.language, { notation: 'compact', maximumFractionDigits: 0 })
  const daily = usage.filter(row => row.day && !row.model).sort((a, b) => String(a.day).localeCompare(String(b.day)))
  const models = usage.filter(row => row.model && !row.day).sort((a, b) => b.calls - a.calls)
  const peak = Math.max(1, ...daily.map(row => row.calls))
  const leader = models[0]
  return <div className="grid min-w-0 gap-4 lg:grid-cols-3">
    <section className="panel grid content-start gap-4 lg:col-span-2">
      <h2 className="text-lg font-semibold">{t('app:byDay')} · UTC</h2>
      <ol className="@container grid grid-cols-7 gap-1 text-center text-xs tabular-nums sm:gap-2">
        {weekEnding(as_of).days.map(date => {
          const row = daily.find(item => item.day === date)
          return <li key={date} className="grid grid-rows-[1fr_8rem_auto] items-end gap-1">
            <span className="whitespace-nowrap" title={row && String(row.calls)}>
              {row ? <>
                <span aria-hidden className="@md:hidden">{compact.format(row.calls)}</span>
                <span className="sr-only @md:not-sr-only">{row.calls}</span>
              </> : <span aria-label={t('unknown')}>—</span>}
            </span>
            <div aria-hidden className="flex h-full items-end justify-center border-b border-input">
              {row && <span className="w-3/5 max-w-12 rounded-t bg-chart-1 forced-colors:bg-[Highlight]"
                style={{ height: 100 * row.calls / peak + '%' }} />}
            </div>
            <time dateTime={date} title={date}>{date.slice(5).replace('-', '/')}</time>
          </li>
        })}
      </ol>
      {daily.length < 7 && <p className="text-xs text-muted-foreground">{t('missing')}</p>}
      {daily.length > 0 && <Breakdown rows={daily} />}
    </section>
    <section className="panel grid min-w-0 content-start gap-3">
      <h2 className="text-lg font-semibold">{t('app:byModel')}</h2>
      {leader ? <p className="text-sm text-muted-foreground">{t('leader', { model: leader.model, count: leader.calls })}</p>
        : <p>{t('unknown')}</p>}
      <ul className="grid max-h-72 gap-4 overflow-auto text-sm tabular-nums">
        {models.map(row => <li key={row.model} className="grid gap-1">
          <div className="flex flex-wrap items-baseline justify-between gap-1">
            <span>{row.model}</span><span>{t('app:callsCount', { count: row.calls })} · {row.charge_usd} USD</span>
          </div>
          <div aria-hidden className="h-2 rounded-full bg-muted">
            <div className="h-full rounded-full bg-chart-2 forced-colors:bg-[Highlight]"
              style={{ width: 100 * row.calls / (leader?.calls || 1) + '%' }} />
          </div>
        </li>)}
      </ul>
    </section>
  </div>
}
