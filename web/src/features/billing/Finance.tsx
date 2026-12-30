import { Link } from 'react-router'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { useRead } from '../../api/useRead'
import { CommandForm } from '../../shared/ui/CommandForm'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function BillingOverview() {
  const { t } = useTranslation('billing')
  const wallets = useRead('reconcile', {})
  return <section className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('finance')}</h1>
    <nav className="flex flex-wrap gap-4 text-action underline">
      <Link to="/admin/subscriptions">{t('subscriptions')}</Link>
      <Link to="/admin/vouchers">{t('vouchers')}</Link>
      <Link to="/admin/reviews">{t('reviews')}</Link>
    </nav>
    <div className="grid min-w-0 items-start gap-4 md:grid-cols-2">
      <section className="panel grid gap-3">
        <h2 className="font-semibold">{t('adjust')}</h2>
        <CommandForm label={t('adjust')} confirm={t('confirmAdjustment')} submit={async (form, header) => {
          await api('adjustBalance', { header, body: {
            owner_id: String(form.get('user')), reason: String(form.get('reason')),
            change: { currency: 'USD', amount: String(form.get('amount')) },
          } })
          await wallets.refetch()
        }}>
          <Field label={t('user')} control={<input className="control" name="user" inputMode="numeric" pattern="[0-9]+" required />} />
          <Field label={t('change')} control={<input className="control" name="amount" pattern="-?[0-9]+([.][0-9]+)?" required />} />
          <Field label={t('reason')} control={<input className="control" name="reason" required />} />
        </CommandForm>
      </section>
      <section className="panel grid gap-3">
        <h2 className="font-semibold">{t('grant')}</h2>
        <CommandForm label={t('grant')} confirm={t('confirmGrant')} submit={(data, header) => api('grantSubscription', { header, body: {
          user_id: String(data.get('user')), group_id: String(data.get('group')), days: Number(data.get('days')),
          daily: { currency: 'USD', amount: String(data.get('daily')) }, timezone: String(data.get('timezone')),
        } })}>
          {['user','group','days'].map(name => <Field label={t(name)} key={name}
            control={<input className="control" name={name} inputMode="numeric" pattern="[0-9]+" required />} />)}
          <Field label={t('daily')} control={<input className="control" name="daily" inputMode="decimal" required />} />
          <Field label={t('timezone')} control={<input className="control" name="timezone" defaultValue="UTC" required />} />
        </CommandForm>
      </section>
    </div>
    <section className="panel grid min-w-0 gap-3">
      <h2 className="font-semibold">{t('reconciliation')}</h2>
      <RequestStatus state={wallets} />
      {wallets.data?.items.map(w => <div key={w.owner_id} className="flex flex-wrap justify-between gap-2 break-all">
        <span>#{w.owner_id} · {w.booked} {w.currency} · {t('held')} {w.held}</span>
        <span>{t(w.matched ? 'matched' : 'mismatch')}</span>
      </div>)}
    </section>
  </section>
}
