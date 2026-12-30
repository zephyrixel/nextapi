import { useQueryClient } from '@tanstack/react-query'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { request } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Notice } from '@/shared/ui/Notice'
import { Input } from '@/shared/ui/primitives/input'
import { CommandFeedback, useBillingCommand } from '../orders/public'
import { Amount, ReadStatus } from './Details'
import { useBenefits, useCursor } from './queries'
import { RedemptionHistory } from './RedemptionHistory'

function RedeemForm({ onSuccess, again }: { onSuccess: () => void; again: () => void }) {
  const { t } = useTranslation('subscriptions')
  const [invalid, setInvalid] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  const redeem = useBillingCommand('redeem_voucher', () => {
    if (input.current) input.current.value = ''
    onSuccess()
  })
  if (redeem.state.kind === 'committed') return <>
    <Notice kind="success" title={t('done', { id: redeem.state.id })} />
    <Button intent="secondary" label={t('again')} onClick={again} />
  </>
  const fieldError = redeem.error?.issue?.field_errors?.some(issue => issue.field === 'code')
  return <form className="grid min-w-0 gap-4" noValidate onSubmit={event => {
    event.preventDefault()
    if (redeem.locked) return
    const code = input.current?.value.trim() ?? ''
    if (new TextEncoder().encode(code).length !== 64) {
      setInvalid(true)
      input.current?.focus()
      return
    }
    void redeem.submit((key, signal) => request('redeemVoucher', {
      header: { 'Idempotency-Key': key }, body: { code },
    }, signal))
  }} onKeyDown={event => {
    if (event.key === 'Enter' && event.nativeEvent.isComposing) event.preventDefault()
  }}>
    <CommandFeedback command={redeem} message={t('denied')} />
    <Field label={t('code')} required hint={t('codeHint')}
      error={invalid ? t('invalidCode') : fieldError ? t('denied') : ''}
      control={<Input className="min-h-touch" ref={input} name="code" type="password" autoComplete="off"
        spellCheck={false} autoCapitalize="none" disabled={redeem.locked}
        onChange={() => { setInvalid(false); redeem.edit() }} />} />
    <Button intent="primary" type="submit" disabled={redeem.locked}
      busy={redeem.state.kind === 'sending'} label={t('redeem')} />
  </form>
}

export function Redemption() {
  const { t } = useTranslation('subscriptions')
  const client = useQueryClient()
  const cursor = useCursor()
  const [attempt, setAttempt] = useState(0)
  const { data, status } = useBenefits('getWallet', {})

  function refresh() {
    if (cursor.page > 1) cursor.first()
    // The receipt identifies the command, not the voucher or its benefit type.
    for (const op of ['myRedemptions', 'getWallet', 'listSubscriptions']) {
      void client.invalidateQueries({ queryKey: [op] })
    }
  }

  return <section className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('redeem')}</h1>
    <div className="grid min-w-0 items-start gap-4 md:grid-cols-2">
      <div className="panel grid min-w-0 gap-4">
        {data && <p>{t('available')} · <Amount amount={data.available} currency={data.currency} /></p>}
        <ReadStatus status={status} />
        <RedeemForm key={attempt} onSuccess={refresh} again={() => setAttempt(current => current + 1)} />
        <nav className="flex flex-wrap gap-4">
          <Link to="/wallet">{t('wallet')}</Link>
          <Link to="/subscriptions">{t('title')}</Link>
        </nav>
      </div>
      <RedemptionHistory cursor={cursor} />
    </div>
  </section>
}
