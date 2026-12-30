import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command } from '@/features/ops/admin'
import { Dialog } from '@/shared/ui/Dialog'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function Issue({ done }: { done: (value: Schema['Voucher']) => void }) {
  const { t } = useTranslation('billing')
  const [kind, setKind] = useState('balance')
  return <Command op="issueVoucher" action="issue_voucher" label={t('issue')} onDone={done} invalidate={['listVouchers','voucherCounts']}
    confirm={form => [t(kind), form.get('amount'), form.get('beneficiary') || t('anyone')].join(' · ')}
    params={(form, header) => ({ header, body: {
      amount: { amount: String(form.get('amount')), currency: 'USD' }, expires_at: new Date(String(form.get('expires_at'))).toISOString(),
      registration_only: kind === 'registration', ...form.get('beneficiary') && { beneficiary: String(form.get('beneficiary')) },
      ...kind === 'concurrency' && { concurrency: Number(form.get('amount')) },
      ...kind === 'subscriptions' && { group_id: String(form.get('group_id')), days: Number(form.get('days')) },
    } })}>
    <Field label={t('benefit')} control={<select value={kind} className="control" onChange={e => setKind(e.target.value)}>
      {['balance','subscriptions','concurrency','registration'].map(k => <option key={k} value={k}>{t(k)}</option>)}
    </select>} />
    {kind === 'concurrency' ? <Field label={t('concurrency')} control={<Input type="number" name="amount" min={1} max={1000} required />} />
      : <Field label={t('value')} control={<Input name="amount" inputMode="decimal" pattern="[0-9]+([.][0-9]+)?" required />} />}
    {kind === 'subscriptions' && <>
      <Field label={t('group')} control={<Input name="group_id" inputMode="numeric" pattern="[1-9][0-9]*" required />} />
      <Field label={t('days')} control={<Input name="days" type="number" min={1} max={366} required />} />
    </>}
    {kind !== 'registration' && <Field label={t('owner')} control={<Input name="beneficiary" inputMode="numeric" pattern="[1-9][0-9]*" />} />}
    <Field label={t('expires')} control={<Input name="expires_at" type="datetime-local" required />} />
  </Command>
}

export function Delivery({ value, close }: { value: Schema['Voucher']; close: () => void }) {
  const { t } = useTranslation('billing')
  return <Dialog open title={'#' + value.id} description={t(value.delivery ? 'copyNow' : 'alreadyIssued')}
    onOpenChange={open => { if (!open) close() }}>
    {value.delivery && <code className="select-all break-all rounded-control bg-muted p-3">{value.delivery}</code>}
    <Button label={t('done')} intent="primary" onClick={close} />
  </Dialog>
}
