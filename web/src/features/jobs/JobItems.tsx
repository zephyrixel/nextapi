import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link } from 'react-router'
import { StatusText, type StatusKind } from '@/shared/ui/StatusText'
import { ConfirmChange, Download } from './JobActions'
import { pending } from './queries'
import type { JobItem } from './types'

const states: Record<string, StatusKind> = {
  queued: 'info', sending: 'info', failed: 'danger', completed: 'success',
  deleted: 'info', review: 'warning', cancelled: 'info',
}

export function JobItems({ items, detail, refreshing }: { items: JobItem[]; detail: boolean; refreshing: boolean }) {
  const { t, i18n } = useTranslation('jobs')
  const first = items[0]
  if (!first) return null
  const active = items.filter(pending).length
  const available = items.filter(item => item.status === 'completed')
  const known = items.every(item => Object.hasOwn(states, item.status))
  const label = first.model + ' · #' + first.batch_id
  const progress = t('progress', { finished: items.length - active, total: items.length, ready: available.length })
  return <article className="panel grid min-w-0 gap-4">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 className="text-lg font-semibold">
          {detail ? label : <Link to={'/jobs/' + encodeURIComponent(first.batch_id)}>{label}</Link>}
        </h2>
        <p className="text-sm text-muted-foreground">{t('grant')} · #{first.grant_id}</p>
      </div>
      {!detail && <Link to={'/jobs/' + encodeURIComponent(first.batch_id)} aria-label={t('detail') + ' #' + first.batch_id}>
        {t('detail')}
      </Link>}
    </header>
    {known ? <div className="grid gap-2 text-sm tabular-nums">
      <p role="status">{progress}</p>
      <progress aria-label={progress} className="h-2 w-full accent-[var(--chart-1)]"
        value={items.length - active} max={items.length} />
      {items.some(item => item.status === 'review') && <p className="text-warning">{t('reviewHelp')}</p>}
    </div> : <p role="status">{t('unknown')}</p>}
    {detail && <>
      {known && <div className="flex flex-wrap items-center gap-3">
        {items.some(item => item.status === 'queued') &&
          <ConfirmChange item={first} action="cancel_batch" disabled={refreshing} />}
        {!active && available.length > 0 && <>
          <Download item={first} archive />
          <ConfirmChange item={first} action="delete_batch" disabled={refreshing} />
        </>}
      </div>}
      <ul className="divide-y">
        {items.map(item => <li key={item.id} className="flex flex-wrap items-center justify-between gap-3 py-3">
          <div>
            <div className="flex flex-wrap gap-2">
              <span className="font-mono">#{item.id}</span>
              <StatusText kind={Object.hasOwn(states, item.status) ? states[item.status] ?? 'warning' : 'warning'}
                label={Object.hasOwn(states, item.status) ? t(item.status) : t('unknown')} />
            </div>
            <p className="text-sm text-muted-foreground">{t('expires')} <time dateTime={item.expires_at}>
              {formatInstant(item.expires_at, i18n.language)}
            </time></p>
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <Link to={'/calls/' + encodeURIComponent(item.id)}>{t('call')}</Link>
            {item.status === 'completed' && <>
              <Download item={item} />
              <ConfirmChange item={item} action="delete_output" disabled={refreshing} />
            </>}
          </div>
        </li>)}
      </ul>
    </>}
  </article>
}
