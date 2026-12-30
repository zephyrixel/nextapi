import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api, type Schema } from '../../api/http'
import { useIntegrations } from '../../api/integrations'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { Notice } from '../../shared/ui/Notice'

function Code() {
  const { t } = useTranslation('auth')
  return <Field label={t('code')} hint={t('inbox')} required control={
    <input className="control" name="code" autoComplete="one-time-code" autoCapitalize="none" minLength={64} maxLength={64} />
  } />
}

export function VerifySignIn({ flow, back }: { flow: string; back: () => void }) {
  const { t } = useTranslation('auth')
  const verify = useMutation({
    mutationFn: (code: string) => api('verifySession', { body: { flow_id: flow, code } }),
    onSuccess: () => location.assign('/auth/callback'),
    gcTime: 0,
  })
  return <form className="panel mx-auto grid max-w-md gap-5" onSubmit={event => {
    event.preventDefault()
    verify.mutate(String(new FormData(event.currentTarget).get('code')).trim())
  }}>
    <h1 className="page-title">{t('confirmLogin')}</h1>
    <Code />
    {verify.isError && <Notice kind="danger" title={t('invalidCode')} />}
    <Button type="submit" intent="primary" label={t('continue')} busy={verify.isPending} />
    <Button intent="secondary" label={t('back')} onClick={back} />
  </form>
}

export function EmailForm({ purpose }: { purpose: Schema['Purpose'] }) {
  const { t } = useTranslation('auth')
  const [address, setAddress] = useState('')
  const request = useMutation({
    mutationFn: () => api('requestEmail', { body: { purpose, address } }),
    gcTime: 0,
  })
  const confirm = useMutation({
    mutationFn: (form: FormData) => api('confirmEmail', { body: {
      purpose, address, code: String(form.get('code')).trim(), password: String(form.get('password')),
    } }),
    onSuccess: () => location.assign('/login'),
    gcTime: 0,
  })
  return <form className="grid min-w-0 gap-4" onSubmit={event => {
    event.preventDefault()
    if (request.isSuccess) confirm.mutate(new FormData(event.currentTarget))
    else request.mutate()
  }}>
    <h1 className="page-title">{t(purpose === 'register' ? 'new' : 'recover')}</h1>
    <Field label={t('email')} required control={<input className="control" type="email" autoComplete="email"
      value={address} maxLength={96} readOnly={request.isPending || request.isSuccess}
      onChange={e => setAddress(e.target.value)} />} />
    {request.isSuccess && <>
      <Code />
      <Field label={t('newPassword')} hint={t('length')} required control={
        <input className="control" type="password" name="password" autoComplete="new-password" minLength={12} maxLength={256} />
      } />
    </>}
    {(request.isError || confirm.isError) && <Notice kind="danger" title={t(confirm.isError ? 'invalidCode' : 'failed')} />}
    <Button type="submit" intent="primary" label={t(request.isSuccess ? 'continue' : 'sendCode')}
      busy={request.isPending || confirm.isPending} />
    {request.isSuccess && <Button intent="secondary" label={t('startOver')} disabled={confirm.isPending}
      onClick={() => { request.reset(); confirm.reset() }} />}
  </form>
}

export function Recovery() {
  const { t } = useTranslation('auth')
  const options = useIntegrations()
  return <section className="panel mx-auto grid max-w-md gap-5">
    {options.data?.email_recovery ? <EmailForm purpose="reset" /> :
      <p role="status">{t(options.isPending ? 'loading' : 'unavailable', { ns: 'app' })}</p>}
    <Link to="/login" className="text-action underline">{t('back')}</Link>
  </section>
}
