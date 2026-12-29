import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'

export function SignIn() {
  const { t } = useTranslation('auth')
  const [invalid, setInvalid] = useState<string[]>([])
  const [next, setNext] = useState(false)
  const destination = new URLSearchParams(location.search).get('returnTo')
  // Only demo destinations are available before the session flow lands.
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
            <p className="mt-2 text-sm text-secondary">{t('demo')}</p>
          </div>
          <Field
            label={t('email')}
            required
            error={invalid.includes('email') ? t('emailError') : ''}
            control={<input className="control" type="email" name="email" autoComplete="username" />}
          />
          <Field
            label={t('password')}
            required
            error={invalid.includes('password') ? t('passwordError') : ''}
            control={<input className="control" type="password" name="password" autoComplete="current-password" />}
          />
          <Button type="submit" intent="primary" label={t('continue')} />
        </form>
      )}
    </section>
  )
}
