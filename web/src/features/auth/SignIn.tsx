import { PasskeyLogin } from './Passkeys'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { api } from '../../api/http'
import { useMutation } from '@tanstack/react-query'
import { Legal } from './Legal'
import { External } from './External'
import { VerifySignIn } from './VerifySignIn'

export function SignIn() {
  const login = useMutation({
    mutationFn: (body: { name: string; password: string; terms_revision?: string }) => api('createSession', { body }),
    onSuccess: result => {
      if (result.step === 'authenticated') location.assign('/auth/callback')
    },
    gcTime: 0,
  })
  const { t } = useTranslation('auth')
  const [invalid, setInvalid] = useState<string[]>([])
  if (login.data?.step === 'verify' || login.data?.step === 'challenge') return <VerifySignIn otp={login.data.step === 'challenge'} flow={login.data.flow_id} back={login.reset} />
  return (
    <section className="panel mx-auto grid max-w-md gap-6 sm:mt-12">
      <form
        id="sign-in" noValidate
        className="grid gap-5"
        onSubmit={(event) => {
          event.preventDefault()
          const fields = Array.from(event.currentTarget.querySelectorAll('input'))
          const errors = fields.filter((field) => !field.validity.valid)
          setInvalid(errors.map((field) => field.name))
          if (errors.length) errors[0]?.focus()
          else {
            const form = new FormData(event.currentTarget)
            login.mutate({ ...(form.get('terms_revision') ? { terms_revision: String(form.get('terms_revision')) } : {}), name: String(form.get('name')), password: String(form.get('password')) })
          }
        }}
        onInput={(event) => {
          const field = event.target
          if (field instanceof HTMLInputElement && field.validity.valid) {
            setInvalid((previous) => previous.filter((name) => name !== field.name))
          }
        }}
      >
        <div>
          <h1 className="page-title">{t('signIn')}</h1>
        </div>
        <Field
          label={t('name')}
          required
          error={invalid.includes('name') ? t('nameError') : ''}
          control={<input className="control" type="text" name="name" maxLength={96} autoComplete="username" />}
        />
        <Field
          label={t('password')}
          required
          error={invalid.includes('password') ? t('passwordError') : ''}
          control={<input className="control" type="password" name="password" maxLength={256} autoComplete="current-password" />}
        />
        <Legal />
        {login.isError && <p role="alert">{t('failed')}</p>}
        <Button busy={login.isPending} type="submit" intent="primary" label={t('continue')} />
      </form>
      <PasskeyLogin />

      <External purpose="login" />
    </section>
  )
}
