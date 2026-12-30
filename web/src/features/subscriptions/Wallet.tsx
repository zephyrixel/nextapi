import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Button } from '@/shared/ui/primitives/button'
import { Amount, Instant, ReadStatus } from './Details'
import { useBenefits } from './queries'

function Notices() {
  const { t } = useTranslation('subscriptions')
  const { data, status } = useBenefits('listNotices', {})
  return <section className="panel grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('notices')}</h2>
    <ReadStatus status={status} asOf={data?.as_of} />
    {data && (data.items.length ? <ul className="divide-y">
      {data.items.map(notice => <li key={notice.id} className="flex flex-wrap items-center justify-between gap-2 py-3">
        <div className="grid gap-1">
          <p>{notice.kind === 'hold_expired' ? t('holdExpired') : t('noticeOther', { kind: notice.kind })}</p>
          <p className="text-sm text-muted-foreground">{t('call')} <code>#{notice.call_id}</code></p>
        </div>
        <Instant value={notice.created_at} />
      </li>)}
    </ul> : <p className="text-muted-foreground">{t('noNotices')}</p>)}
  </section>
}

export function Wallet() {
  const { t } = useTranslation('subscriptions')
  const { data: wallet, status } = useBenefits('getWallet', {})
  return <section className="grid min-w-0 gap-6">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div className="grid gap-1">
        <h1 className="page-title">{t('wallet')}</h1>
        <ReadStatus status={status} />
      </div>
      <Button asChild className="min-h-touch px-4 text-base">
        <Link to="/purchase">{t('buy')}</Link>
      </Button>
    </header>
    {wallet && <dl className="panel grid min-w-0 gap-4 md:grid-cols-3">
      {(['available', 'booked', 'held'] as const).map(key => <div key={key}
        className="grid min-w-0 content-start gap-2 border-b pb-4 last:border-0 last:pb-0 md:border-r md:border-b-0 md:pr-4 md:pb-0">
        <dt className="text-muted-foreground">{t(key)}</dt>
        <dd className={key === 'available' ? 'text-2xl font-semibold' : 'text-xl font-medium'}>
          <Amount amount={wallet[key]} currency={wallet.currency} />
        </dd>
      </div>)}
    </dl>}
    <nav className="flex flex-wrap items-center gap-x-6 gap-y-2" aria-label={t('links')}>
      {!status.error && <Button variant="link" className="min-h-touch px-0 text-base underline" type="button"
        disabled={status.refreshing} onClick={status.retry}>{t('refresh')}</Button>}
      <Link to="/redeem">{t('redeem')}</Link>
      <Link to="/subscriptions">{t('title')}</Link>
      <Link to="/dashboard">{t('dashboard')}</Link>
    </nav>
    <Notices />
  </section>
}
