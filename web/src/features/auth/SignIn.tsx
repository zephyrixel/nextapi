import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'

import { useIntegrations } from '../../api/integrations'
import { api } from '../../api/http'
import { useMutation } from '@tanstack/react-query'
import { External } from './External'

export function SignIn() {
  const { data } = useIntegrations()
  const login = useMutation({
    mutationFn: (body: { name: string; password: string }) => api('createSession', { body }),
    onSuccess: result => {
      if (result.step === 'authenticated') location.assign('/auth/callback')
    },
    gcTime: 0,
  })
  const { t } = useTranslation('auth')
  const [invalid, setInvalid] = useState<string[]>([])
  const [next, setNext] = useState(false)
  const destination = new URLSearchParams(location.search).get('returnTo')
  const target = destination === '/checkout/demo' ? destination : '/'
  return (
    <section className="panel mx-auto grid max-w-md gap-6 sm:mt-12">
      {next ? (
        <>
          <h1 className="page-title" tabIndex={-1} ref={(heading) => heading?.focus()}>
            {t('verify')}
          </h1>
          <p role="status">{t('local', { target })}</p>
          <Button intent="secondary" label={t('back')} onClick={() => setNext(false)} />
        </>
      ) : (
        <form
          noValidate
          className="grid gap-5"
          onSubmit={(event) => {
            event.preventDefault()
            const fields = Array.from(event.currentTarget.querySelectorAll('input'))
            const errors = fields.filter((field) => !field.validity.valid)
            setInvalid(errors.map((field) => field.name))
            if (errors.length) errors[0]?.focus()
            else if (data?.enabled) login.mutate({ name: fields[0]!.value, password: fields[1]!.value })
            else setNext(true)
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
            {!data?.enabled && <p className="mt-2 text-sm text-secondary">{t('demo')}</p>}
          </div>
          <Field
            label={t(data?.enabled ? 'name' : 'email')}
            required
            error={invalid.includes('email') ? t('emailError') : ''}
            control={<input className="control" type={data?.enabled ? "text" : "email"} name="email" autoComplete="username" />}
          />
          <Field
            label={t('password')}
            required
            error={invalid.includes('password') ? t('passwordError') : ''}
            control={<input className="control" type="password" name="password" autoComplete="current-password" />}
          />
          {login.isError && <p role="alert">{t('failed')}</p>}
          <Button busy={login.isPending} type="submit" intent="primary" label={t('continue')} />
        </form>
      )}
      {data?.enabled && <External purpose="login" />}
    </section>
  )
}
