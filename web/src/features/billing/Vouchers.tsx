import { Promotions } from './Promotions'
import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

function Issue({ refresh }: { refresh: () => void }) {
  const { t } = useTranslation('billing')
  const [registration, setRegistration] = useState(false)
  const [intent, setIntent] = useState(() => crypto.randomUUID())
  const issue = useMutation({
    gcTime: 0,
    mutationFn: (body: Schema['VoucherIssue']) => api('issueVoucher', {
      header: { 'Idempotency-Key': intent }, body,
    }),
    onSuccess: refresh,
  })
  if (issue.data) return <div className="panel grid min-w-0 gap-3">
    <p role="status">#{issue.data.id} · {t(issue.data.delivery ? 'copyNow' : 'alreadyIssued')}</p>
    <code className="select-all break-all">{issue.data.delivery}</code>
    <Button label={t('done')} intent="secondary" onClick={() => { issue.reset(); setIntent(crypto.randomUUID()) }} />
  </div>
  return <form className="panel grid gap-4" onChange={() => setIntent(crypto.randomUUID())} onSubmit={e => {
    e.preventDefault()
    const fields = new FormData(e.currentTarget)
    const beneficiary = String(fields.get('owner') ?? '')
    if (!beneficiary && !registration && !confirm(t('anyone'))) return
    issue.mutate({
      registration_only: registration, beneficiary: beneficiary || null, expires_at: new Date(String(fields.get('expires'))).toISOString(),
      amount: { currency: 'USD', amount: String(fields.get('amount')) },
    })
  }}>
    <fieldset className="grid min-w-0 gap-3 sm:grid-cols-3" disabled={issue.isPending}>
      <Field label={t('value')} control={<input className="control" name="amount" required inputMode="decimal" pattern="[0-9]+([.][0-9]+)?" />} />
      <Field label={t('owner')} control={<input className="control" disabled={registration} name="owner" inputMode="numeric" pattern="[0-9]+" />} />
      <Field label={t('expires')} control={<input className="control" name="expires" required type="datetime-local" />} />
      <label><input type="checkbox" checked={registration} onChange={e => setRegistration(e.target.checked)} /> {t('registration')}</label>
    </fieldset>
    <Button label={t('issue')} busy={issue.isPending} type="submit" intent="primary" />
    <RequestStatus state={issue} />
  </form>
}

export function Vouchers() {
  const { t, i18n } = useTranslation('billing')
  const [cursor, setCursor] = useState<string>()
  const list = useRead('listVouchers', { query: cursor ? { cursor } : {} })
  const refresh = () => cursor ? setCursor(undefined) : void list.refetch()
  const revoke = useMutation({
    mutationFn: (id: string) => api('revokeVoucher', { path: { id }, header: { 'Idempotency-Key': crypto.randomUUID() } }),
    onSettled: () => list.refetch(),
  })
  return <section className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('vouchers')}</h1>
    <Issue refresh={refresh} />
    <RequestStatus state={list} />
    <RequestStatus state={revoke} />
    {list.data?.items.map(row => <article className="panel flex flex-wrap items-center justify-between gap-2 break-all" key={row.id}>
      <span>#{row.id} {row.registration_only && t('registration')} · {row.amount} USD · {t('voucher.' + row.state)}</span>
      <span>{t(row.redeemed_at ? 'redeemedBy' : 'owner')} · {row.redeemed_by ?? row.beneficiary ?? '—'}</span>
      <time>{new Date(row.redeemed_at ?? row.expires_at).toLocaleString(i18n.language)}</time>
      {row.state === 'active' && <Button intent="danger" label={t('revoke')} disabled={revoke.isPending}
        onClick={() => { if (confirm(t('confirmRevoke'))) revoke.mutate(row.id) }} />}
    </article>)}
    {list.data?.next_cursor && <Button label={t('next')} intent="secondary" onClick={() => setCursor(list.data?.next_cursor ?? undefined)} />}
    {cursor && <Button label={t('first')} intent="secondary" onClick={() => setCursor(undefined)} />}
    <Promotions />
  </section>
}
