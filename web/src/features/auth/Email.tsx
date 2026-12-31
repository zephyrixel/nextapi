import { useState, type ReactNode } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api, type Schema } from '@/api/http'
import { useIntegrations } from '@/api/integrations'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Notice } from '@/shared/ui/Notice'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { NewPassword } from './NewPassword'
import { Code } from './VerifySignIn'
import { Signup } from './Signup'

export function EmailForm({ purpose, children }: { purpose: Schema['Purpose']; children?: ReactNode }) {
  const { t } = useTranslation('auth')
  const [address, setAddress] = useState('')
  const options = useIntegrations()
  const [attempt, setAttempt] = useState(0)
  const request = useMutation({
    mutationFn: async (form: FormData) => {
      const registration = purpose === 'register' ? {
        invitation: String(form.get('invitation') ?? '').trim() || null,
        promotion: String(form.get('promotion') ?? '').trim() || null,
      } : {}
      const challenge = form.get('challenge') ?? form.get('cf-turnstile-response')
      await api('requestEmail', { body: {
        purpose, address, ...registration, ...(challenge && { challenge: String(challenge) }),
      } })
      const revision = form.get('terms')
      return { ...registration, ...(revision && { terms_revision: String(revision) }) }
    },
    onError: () => setAttempt(value => value + 1),
    retry: false, gcTime: 0,
  })
  const confirm = useMutation({
    mutationFn: (form: FormData) => api('confirmEmail', { body: {
      ...request.data, purpose, address, code: String(form.get('code')).trim(), password: String(form.get('password')),
    } }),
    onError: () => void options.refetch(),
    retry: false, gcTime: 0,
  })
  const busy = request.isPending || confirm.isPending
  if (confirm.isSuccess) return <Notice kind="success" title={t(purpose === 'register' ? 'registered' : 'recovered')} />
  return <>
    <form className="grid min-w-0 gap-4" onSubmit={event => {
      event.preventDefault()
      if (busy) return
      if (request.isSuccess) confirm.mutate(new FormData(event.currentTarget))
      else request.mutate(new FormData(event.currentTarget))
    }}>
      <p role="status" className="text-sm text-muted-foreground">{t(request.isSuccess ? 'mailStep' : 'addressStep')}</p>
      <Field label={t('email')} control={<Input type="email" required autoComplete="email" value={address}
        maxLength={96} readOnly={busy || request.isSuccess} onChange={e => setAddress(e.target.value)} />} />
      {!request.isSuccess && purpose === 'register' && options.data &&
        <fieldset disabled={request.isPending} className="grid min-w-0 gap-3">
          <Signup address={address} options={options.data} attempt={attempt} />
        </fieldset>}
      {request.isSuccess && <>
        <Code />
        <NewPassword />
      </>}
      {(request.isError || confirm.isError) && <Notice kind="danger" title={t(confirm.isError ? 'invalidCode' : 'failed')} />}
      <Button type="submit" intent="primary" label={t(request.isSuccess ? 'continue' : 'sendCode')} busy={busy} />
      {request.isSuccess && <Button intent="secondary" label={t('startOver')} disabled={busy}
        onClick={() => { request.reset(); confirm.reset(); void options.refetch() }} />}
    </form>
    {!request.isSuccess && children}
  </>
}

export function Recovery() {
  const { t } = useTranslation('auth')
  const options = useIntegrations()
  return <section className="panel mx-auto grid max-w-md gap-5">
    <h1 className="page-title">{t('recover')}</h1>
    <RequestStatus state={options} />
    {options.isSuccess && (options.data.email_recovery ? <EmailForm purpose="reset" /> : <p>{t('recoveryClosed')}</p>)}
    <Link to="/login">{t('back')}</Link>
  </section>
}
