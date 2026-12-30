import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { formatTender, Loading, Problem } from '../orders/public'
import type { useBenefits, useCursor } from './queries'

// PostgreSQL ledger amounts can carry more than two significant decimal places.
export function Amount({ amount, currency = 'USD' }: { amount: string; currency?: string }) {
  const { i18n } = useTranslation('subscriptions')
  const [whole, fraction = ''] = amount.replace(/^-/, '').split('.')
  const digits = fraction.replace(/0+$/, '').padEnd(2, '0')
  const formatted = formatTender({ currency, minor_units: whole + digits, scale: digits.length }, i18n.language)
  return <bdi className="tabular-nums">{amount.startsWith('-') && '−'}{formatted ?? '—'}</bdi>
}

export function Instant({ value, zone }: { value: string; zone?: string }) {
  const { i18n } = useTranslation('subscriptions')
  // Referral history uses postgres timestamps, which may end in a bare offset hour.
  const date = new Date(value.replace(' ', 'T').replace(/([+-]\d\d)$/, '$1:00'))
  if (!Number.isFinite(date.getTime())) return <>—</>
  const format = (timeZone?: string) => date.toLocaleString(i18n.language, {
    dateStyle: 'medium', timeStyle: 'short', timeZone,
  })
  let label: string
  try {
    label = format(zone)
  } catch {
    label = format('UTC') + ' UTC'
  }
  return <time dateTime={date.toISOString()} className="tabular-nums">{label}</time>
}

export function ReadStatus({ status, asOf }: {
  status: ReturnType<typeof useBenefits>['status']
  asOf?: string | undefined
}) {
  const { t } = useTranslation('subscriptions')
  const { error, pending, retry, refreshing, updated } = status
  if (pending) return <Loading />
  return <>
    {error && <Problem error={error} retry={retry} />}
    {updated > 0 && <p className="text-sm text-muted-foreground">
      {t(error ? 'outdated' : 'asOf')} <Instant value={asOf ?? new Date(updated).toISOString()} />
      <span role="status">{refreshing && ' · ' + t('refreshing')}</span>
    </p>}
  </>
}

export function Pager({ cursor, next }: {
  cursor: ReturnType<typeof useCursor>
  next: string | null | undefined
}) {
  const { t } = useTranslation('subscriptions')
  if (!next && cursor.page === 1) return null
  return <nav className="flex flex-wrap items-center justify-between gap-2" aria-label={t('pages')}>
    <div className="flex flex-wrap gap-2">
      {cursor.page > 2 && <Button intent="secondary" label={t('first')} onClick={cursor.first} />}
      {cursor.page > 1 && <Button intent="secondary" label={t('previous')} onClick={cursor.previous} />}
    </div>
    <span role="status" className="text-sm tabular-nums">{t('page', { page: cursor.page })}</span>
    {next && <Button intent="secondary" label={t('more')} onClick={() => cursor.next(next)} />}
  </nav>
}
