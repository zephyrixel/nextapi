import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { request, type Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import { Field } from '@/shared/ui/Field'
import { Notice } from '@/shared/ui/Notice'
import { Input } from '@/shared/ui/primitives/input'
import { CommandFeedback, Loading, Problem } from './Feedback'
import { canRequestRefund, formatTender, refundMinor } from './order'
import { useOrder } from './queries'
import { useBillingCommand } from './useBillingCommand'

function Application({ order, disabled }: { order: Schema['OrderView']; disabled: boolean }) {
  const { t, i18n } = useTranslation('orders')
  const [open, setOpen] = useState(false)
  const [amount, setAmount] = useState('')
  const [reason, setReason] = useState('')
  const [validate, setValidate] = useState(false)
  const refund = useBillingCommand('refund_request')
  const minor = refundMinor(amount)
  const tender = minor ? { currency: 'USD', scale: 2, minor_units: minor } : null
  const description = reason.trim()
  const fields = refund.error?.issue?.field_errors
  const invalidAmount = !minor || fields?.some(e => e.field === 'amount' || e.field.startsWith('amount.'))
  const invalidReason = !description || new TextEncoder().encode(description).length > 128 ||
    fields?.some(e => e.field === 'reason')
  const locked = disabled || refund.locked

  function submit() {
    if (!tender || invalidAmount || invalidReason || locked) return
    setOpen(false)
    void refund.submit((key, signal) => request('requestRefund', {
      header: { 'Idempotency-Key': key }, path: { id: order.id }, body: { amount: tender, reason: description },
    }, signal))
  }

  if (refund.state.kind === 'committed') {
    return <Notice kind="success" title={t('refund.receipt', { id: refund.state.id })} />
  }

  return <form className="grid min-w-0 gap-4" noValidate onSubmit={event => {
    event.preventDefault()
    if (locked) return
    setValidate(true)
    if (invalidAmount || invalidReason) {
      event.currentTarget.querySelector<HTMLElement>(invalidAmount ? '[name=amount]' : '[name=reason]')?.focus()
    } else setOpen(true)
  }} onChange={refund.edit} onKeyDown={event => {
    if (event.key === 'Enter' && event.nativeEvent.isComposing) event.preventDefault()
  }}>
    <CommandFeedback command={refund} message={t('refund.rejected')} />
    <fieldset className="grid min-w-0 gap-4" disabled={locked}>
      <Field required label={t('refund.amount')} hint={t('refund.amountHint')}
        error={validate && invalidAmount ? t('refund.invalidAmount') : ''}
        control={<Input className="min-h-touch tabular-nums" name="amount" inputMode="decimal" autoComplete="off"
          value={amount} onChange={event => setAmount(event.target.value)} />} />
      <Field required label={t('refund.reason')} hint={t('refund.reasonHint')}
        error={validate && invalidReason ? t('refund.invalidReason') : ''}
        control={<textarea className="control resize-y" rows={3} name="reason" autoComplete="off"
          value={reason} onChange={event => setReason(event.target.value)} />} />
      <Button type="submit" intent="primary" label={t('refund.review')} busy={refund.state.kind === 'sending'} />
    </fieldset>
    <Dialog open={open} onOpenChange={setOpen} title={t('refund.confirm')} description={t('refund.note')}>
      <p className="font-mono">#{order.id}</p>
      <strong className="text-lg tabular-nums">{tender && formatTender(tender, i18n.language)}</strong>
      <p className="whitespace-pre-wrap">{description}</p>
      <div className="flex flex-wrap justify-end gap-2">
        <Button label={t('refund.edit')} intent="secondary" onClick={() => setOpen(false)} />
        <Button label={t('refund.submit')} intent="primary" disabled={locked} onClick={submit} />
      </div>
    </Dialog>
  </form>
}

export function Refund({ id }: { id: string }) {
  const { t, i18n } = useTranslation('orders')
  const { data: order, error, isPending, isFetching, refetch } = useOrder(id)
  return <section className="mx-auto grid max-w-xl gap-4">
    <header className="flex flex-wrap items-center justify-between gap-2">
      <h1 className="page-title">{t('refund.title')}</h1>
      <Link to={'/orders/' + id}>{t('refund.back')}</Link>
    </header>
    {isPending && <Loading />}
    {error && <Problem error={error} retry={() => void refetch()} />}
    {order && <div className="panel grid min-w-0 gap-5">
      <div className="grid gap-2 border-b pb-4">
        <h2 className="text-lg font-semibold">{t('refund.original')} <code>#{id}</code></h2>
        <p>{t('product')} · <bdi>{order.product_id}</bdi></p>
        <p className="flex flex-wrap justify-between gap-2">
          {t('total')} <strong className="tabular-nums">{formatTender(order.total, i18n.language) ?? '—'}</strong>
        </p>
      </div>
      {canRequestRefund(order) ? <Application order={order} disabled={isFetching || !!error} /> :
        <p role="status" className="text-muted-foreground">{t('refund.unavailable')}</p>}
    </div>}
  </section>
}
