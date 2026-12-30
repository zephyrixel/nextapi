import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { request, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'

export function Login({ enter }: { enter: (user: Schema['Me']) => void }) {
  const { t } = useTranslation('simulation')
  const [state, setState] = useState<'ready' | 'busy' | 'error'>('ready')
  return (
    <form className="panel mx-auto grid max-w-md gap-5 sm:mt-12" onSubmit={async event => {
      event.preventDefault()
      const form = new FormData(event.currentTarget)
      setState('busy')
      const result = await request('createSession', { body: { name: String(form.get('name')), password: String(form.get('password')) } })
      if (result.kind === 'success' && result.data.step === 'authenticated') enter(result.data.user)
      else setState('error')
    }}>
      <h1 className="page-title">{t('title')}</h1>
      <p className="text-secondary">{t('sandbox')}</p>
      <Field label={t('user')} control={<input className="control" name="name" autoComplete="username" required />} />
      <Field label={t('password')} control={<input className="control" type="password" name="password" autoComplete="current-password" required />} />
      {state === 'error' && <p role="alert">{t('signError')}</p>}
      <Button type="submit" intent="primary" label={t('signin')} busy={state === 'busy'} />
    </form>
  )
}
