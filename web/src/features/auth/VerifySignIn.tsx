import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate } from 'react-router'
import { api, type Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Notice } from '@/shared/ui/Notice'
import { Input } from '@/shared/ui/primitives/input'

export function Code() {
  const { t } = useTranslation('login')
  return <Field label={t('code')} hint={t('inbox')} control={
    <Input required name="code" autoComplete="one-time-code" autoCapitalize="none" minLength={64} maxLength={64} />
  } />
}

export function UnsupportedStep() {
  const { t } = useTranslation('login')
  return <section className="panel mx-auto grid max-w-md gap-4">
    <h1 className="page-title">{t('continueLogin')}</h1>
    <p>{t('unsupported')}</p>
    <Link to="/login" reloadDocument replace>{t('back')}</Link>
  </section>
}

export function LoginStep({ step, back }: { step: Schema['SessionResult']; back: () => void }) {
  const { t } = useTranslation('login')
  const [next, setNext] = useState(step)
  const verify = useMutation({
    mutationFn: (body: Schema['VerifyLogin']) => api('verifySession', { body }),
    onSuccess: result => {
      // Verification can already be on the callback route. Clear its pending
      // step before checking the newly established session.
      if (result.step === 'authenticated') location.replace('/auth/callback')
      else setNext(result)
    },
    retry: false, gcTime: 0,
  })
  if (next.step === 'authenticated') return <Navigate replace to="/auth/callback" />
  if (next.step !== 'verify' && next.step !== 'challenge') return <UnsupportedStep />
  return <form className="panel mx-auto grid max-w-md gap-4" key={next.step} onSubmit={event => {
    event.preventDefault()
    if (!verify.isPending) verify.mutate({ flow_id: next.flow_id, code: String(new FormData(event.currentTarget).get('code')).trim() })
  }}>
    <h1 className="page-title">{t('confirmLogin')}</h1>
    {next.step === 'challenge' ? <Field label={t('factorCode')} control={
      <Input name="code" inputMode="numeric" autoComplete="one-time-code" required pattern="[0-9]{6}" />
    } /> : <Code />}
    {verify.isError && <Notice kind="danger" title={t('invalidCode')} />}
    <Button type="submit" intent="primary" label={t('continue')} busy={verify.isPending} />
    <Button intent="secondary" label={t('back')} disabled={verify.isPending} onClick={back} />
  </form>
}
