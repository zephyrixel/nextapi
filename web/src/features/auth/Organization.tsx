import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'
import { access } from './access'

interface Memberships { organizations: { organization: string; attributes: Record<string, string | number[]> }[]; complete_email: boolean }

export function Organization() {
  const { t } = useTranslation('auth')
  const [email, setEmail] = useState('')
  const membership = useQuery({ queryKey: ['organizations'], queryFn: () => access<Memberships>('me/organizations'), gcTime: 0 })
  const bind = useMutation({
    mutationFn: async (form: FormData) => {
      if (email) {
        await access('me/email', 'POST', { action: 'confirm', address: email, code: form.get('code') })
        location.replace('/login')
      } else {
        const address = String(form.get('address'))
        await access('me/email', 'POST', { action: 'request', address, password: '' }, String(form.get('otp') ?? ''))
        setEmail(address)
      }
    },
    gcTime: 0, retry: false,
  })
  if (!membership.data?.organizations.length) return null
  return <section className="grid gap-3 border-t border-control pt-4 [overflow-wrap:anywhere]">
    <h2 className="font-semibold">{t('company')}</h2>
    {membership.data.organizations.map((o, i) => <div key={i}>
      <p>{o.organization}</p>
      {Object.entries(o.attributes).map(([k, v]) => <p key={k}>{k} · {String(v)}</p>)}
    </div>)}
    {membership.data.complete_email && <form key={email} className="grid gap-3" onSubmit={e => {
      e.preventDefault()
      bind.mutate(new FormData(e.currentTarget))
    }}>
      <p>{t('orgHint')}</p>
      {email ? <label>{t('confirmNotice', { address: email })}<input className="control" name="code" required autoComplete="one-time-code" /></label> : <>
        <label>{t('email')}<input className="control" type="email" name="address" required /></label>
        <label>{t('otp')}<input className="control" name="otp" inputMode="numeric" autoComplete="one-time-code" /></label>
      </>}
      <Button type="submit" intent="secondary" busy={bind.isPending} label={t(email ? 'orgMail' : 'sendNotice')} />
      {bind.isError && <Notice kind="danger" title={t('failed')} />}
    </form>}
  </section>
}
