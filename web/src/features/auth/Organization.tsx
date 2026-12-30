import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { access, isRecord } from './access'
import { Code } from './VerifySignIn'

async function memberships(signal: AbortSignal) {
  const data = await access('me/organizations', { signal })
  if (!isRecord(data) || !Array.isArray(data.organizations) || typeof data.complete_email !== 'boolean') throw new Error('invalid')
  const organizations = data.organizations.map((item: unknown) => {
    if (!isRecord(item) || typeof item.organization !== 'string' || !isRecord(item.attributes)) throw new Error('invalid')
    const attributes = Object.entries(item.attributes).map(([name, value]) => {
      if (typeof value !== 'string' && !(Array.isArray(value) && value.every(n => typeof n === 'number'))) throw new Error('invalid')
      return { name, value: String(value) }
    })
    return { name: item.organization, attributes }
  })
  return { organizations, complete: data.complete_email }
}

function BindEmail({ complete }: { complete: boolean }) {
  const { t } = useTranslation('auth')
  const [email, setEmail] = useState('')
  const bind = useMutation({
    mutationFn: ({ body, otp }: { body: Schema['BindEmail']; otp: string }) =>
      api('bindEmail', { body, ...(otp && { header: { 'X-Authenticator-Code': otp } }) }),
    onSuccess: (_, { body }) => {
      if (body.action === 'request') setEmail(body.address)
      else location.replace('/login')
    },
    gcTime: 0, retry: false,
  })
  return <form key={email} className="grid min-w-0 gap-3" onSubmit={event => {
    event.preventDefault()
    if (bind.isPending) return
    const form = new FormData(event.currentTarget)
    const body: Schema['BindEmail'] = email ? { action: 'confirm', address: email, code: String(form.get('code')).trim() }
      : { action: 'request', address: String(form.get('address')).trim(), password: String(form.get('password') ?? '') }
    bind.mutate({ body, otp: String(form.get('otp') ?? '') })
  }}>
    <h2 className="text-lg font-semibold">{t('orgMail')}</h2>
    <p className="text-sm text-muted-foreground">{t('orgHint')}</p>
    {email ? <><p>{email}</p><Code /></> : <>
      <Field label={t('email')} control={<Input type="email" name="address" required autoComplete="email" />} />
      {!complete && <Field label={t('password')} control={<Input type="password" name="password" required autoComplete="current-password" />} />}
      <Field label={t('otp')} control={<Input name="otp" inputMode="numeric" autoComplete="one-time-code" />} />
    </>}
    <RequestStatus state={bind} />
    <Button type="submit" intent="secondary" busy={bind.isPending} label={t(email ? 'orgMail' : 'sendCode')} />
    {email && <Button intent="secondary" label={t('changeAddress')} disabled={bind.isPending}
      onClick={() => { setEmail(''); bind.reset() }} />}
  </form>
}

export function Organization() {
  const { t } = useTranslation('auth')
  const membership = useQuery({ queryKey: ['organizations'], queryFn: ({ signal }) => memberships(signal), gcTime: 0 })
  return <section className="panel grid min-w-0 gap-4">
    <h2 className="text-lg font-semibold">{t('company')}</h2>
    <RequestStatus state={membership} />
    {membership.isError && <Button intent="secondary" label={t('retry')} onClick={() => void membership.refetch()} />}
    {membership.isSuccess && <>
      {!membership.data.organizations.length && <p className="text-sm text-muted-foreground">{t('app:empty')}</p>}
      {membership.data.organizations.map(org => <div key={org.name}>
        <h3 className="font-medium">{org.name}</h3>
        {org.attributes.map(attr => <p key={attr.name} className="text-sm">{attr.name} · {attr.value}</p>)}
      </div>)}
      <div className="border-t pt-4"><BindEmail complete={membership.data.complete} /></div>
    </>}
  </section>
}
