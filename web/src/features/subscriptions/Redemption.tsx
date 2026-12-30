import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { Notice } from '../../shared/ui/Notice'

export function Redemption() {
  const { t } = useTranslation('subscriptions')
  const [operation] = useState(() => crypto.randomUUID())
  const wallet = useQuery({ queryKey: ['getWallet'], queryFn: ({ signal }) => api('getWallet', {}, signal), gcTime: 0 })
  const redeem = useMutation({
    mutationFn: (code: string) => api('redeemVoucher', { header: { 'Idempotency-Key': operation }, body: { code } }),
    onSuccess: () => { void wallet.refetch() },
    gcTime: 0,
  })
  return <section className="panel mx-auto grid max-w-md gap-4">
    <h1 className="page-title">{t('redeem')}</h1>
    {wallet.data && <p>{t('balance')} · {wallet.data.available} {wallet.data.currency}</p>}
    {redeem.isSuccess ? <p role="status">{t('done')}</p> :
      <form className="grid gap-4" onSubmit={e => {
        e.preventDefault()
        redeem.mutate(String(new FormData(e.currentTarget).get('code')).trim())
      }}>
        <Field label={t('code')} required control={
          <input type="password" autoComplete="off" className="control" name="code" maxLength={64} />
        } />
        <Button intent="primary" type="submit" busy={redeem.isPending} label={t('redeem')} />
      </form>}
    {redeem.isError && <Notice kind="danger" title={t('denied')} />}
    <Link to="/dashboard" className="text-action underline">{t('dashboard')}</Link>
  </section>
}
