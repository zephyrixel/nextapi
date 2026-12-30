import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Wallet() {
  const { t, i18n } = useTranslation('subscriptions')
  const [cursor, setCursor] = useState<string>()
  const wallet = useRead('getWallet', {})
  const history = useRead('myRedemptions', { query: cursor ? { cursor } : {} })
  return <section className="panel mx-auto grid max-w-xl gap-4">
    <h1 className="page-title">{t('wallet')}</h1>
    <RequestStatus state={wallet} />
    {wallet.data && <dl className="grid gap-2 tabular-nums">
      {(['available', 'booked', 'held'] as const).map(key =>
        <div className="flex flex-wrap justify-between gap-2" key={key}>
          <dt>{t(key)}</dt><dd className="break-all">{wallet.data[key]} {wallet.data.currency}</dd>
        </div>)}
    </dl>}
    <nav className="flex flex-wrap gap-4 text-action underline">
      <Link to="/redeem">{t('redeem')}</Link><Link to="/subscriptions">{t('title')}</Link>
      <Link to="/dashboard">{t('dashboard')}</Link>
    </nav>
    <h2 className="text-lg font-semibold">{t('history')}</h2>
    <RequestStatus state={history} />
    {history.data?.items.map(row => <div className="flex flex-wrap justify-between gap-2 border-t border-subtle pt-2" key={row.id}>
      <span>#{row.id} · {row.amount} USD</span>
      {row.redeemed_at && <time>{new Date(row.redeemed_at).toLocaleString(i18n.language)}</time>}
    </div>)}
    {!history.data?.items.length && history.isSuccess && <p>{t('empty', { ns: 'app' })}</p>}
    {history.data?.next_cursor && <Button intent="secondary" label={t('more')} onClick={() => setCursor(history.data?.next_cursor ?? undefined)} />}
    {cursor && <Button intent="secondary" label={t('first')} onClick={() => setCursor(undefined)} />}
  </section>
}
