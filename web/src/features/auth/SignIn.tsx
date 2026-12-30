import { useMutation } from '@tanstack/react-query'
import { lazy, Suspense, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api, type Schema } from '@/api/http'
import { useIntegrations } from '@/api/integrations'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { External } from './External'
import { Legal, useLoginTerms } from './Legal'
import { PasskeyLogin } from './PasskeyLogin'

const LoginStep = lazy(async () => ({ default: (await import('./VerifySignIn')).LoginStep }))

export function SignIn() {
  const { t } = useTranslation('login')
  const consent = useLoginTerms()
  const options = useIntegrations()
  const [step, setStep] = useState<Schema['SessionResult']>()
  const [invalid, setInvalid] = useState<string[]>([])
  const composing = useRef(false)
  const login = useMutation({
    mutationFn: (body: Schema['SessionRequest']) => api('createSession', { body }),
    onSuccess: setStep,
    onError: () => void consent.reload(),
    gcTime: 0, retry: false,
  })
  if (step) return <Suspense fallback={<p role="status">{t('app:loading')}</p>}>
    <LoginStep step={step} back={() => { login.reset(); setStep(undefined) }} />
  </Suspense>
  return <section className="panel mx-auto grid max-w-md gap-4 sm:mt-12">
    <h1 className="page-title">{t('signIn')}</h1>
    <form id="sign-in" className="grid gap-4" noValidate
      onCompositionStart={() => { composing.current = true }}
      onCompositionEnd={() => { composing.current = false }}
      onKeyDown={event => { if (event.key === 'Enter' && event.nativeEvent.isComposing) event.preventDefault() }}
      onSubmit={event => {
        event.preventDefault()
        if (composing.current || login.isPending) return
        const fields = Array.from(event.currentTarget.querySelectorAll('input'))
        const errors = fields.filter(field => !field.validity.valid)
        setInvalid(errors.map(field => field.name))
        if (errors.length || !consent.allowed) {
          errors[0]?.focus()
          return
        }
        const form = new FormData(event.currentTarget)
        login.mutate({
          name: String(form.get('name')).trim(), password: String(form.get('password')),
          ...(consent.revision && { terms_revision: consent.revision }),
        })
      }}
      onInput={event => {
        const field = event.target
        if (field instanceof HTMLInputElement && field.validity.valid) {
          setInvalid(previous => previous.filter(name => name !== field.name))
        }
      }}>
      <Field label={t('name')} error={invalid.includes('name') ? t('nameError') : ''}
        control={<Input required name="name" maxLength={96} autoComplete="username" autoCapitalize="none" pattern=".*\S.*" />} />
      <Field label={t('password')} error={invalid.includes('password') ? t('passwordError') : ''}
        control={<Input required type="password" name="password" maxLength={256} autoComplete="current-password" />} />
      <Legal consent={consent} />
      {login.isError && <p role="alert" className="text-destructive">{t('loginFailed')}</p>}
      <Button busy={login.isPending} disabled={!consent.allowed} type="submit" intent="primary" label={t('continue')} />
    </form>
    <PasskeyLogin onStep={setStep} disabled={login.isPending || !consent.allowed} />
    {!consent.adminOnly && <External purpose="login" consent={consent} />}
    {options.data?.email_recovery && <Link to="/recovery">{t('recover')}</Link>}
  </section>
}
