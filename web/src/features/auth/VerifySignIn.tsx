import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { Notice } from '../../shared/ui/Notice'

export function Code() {
  const { t } = useTranslation('auth')
  return <Field label={t('code')} hint={t('inbox')} required control={
    <input className="control" name="code" autoComplete="one-time-code" autoCapitalize="none" minLength={64} maxLength={64} />
  } />
}

export function VerifySignIn({ flow, back, otp }: { otp: boolean; flow: string; back: () => void }) {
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
    {otp ? <Field label={t('otp')} control={<input className="control" name="code" inputMode="numeric" autoComplete="one-time-code" required pattern="[0-9]{6}" />} /> : <Code />}
    {verify.isError && <Notice kind="danger" title={t('invalidCode')} />}
    <Button type="submit" intent="primary" label={t('continue')} busy={verify.isPending} />
    <Button intent="secondary" label={t('back')} onClick={back} />
  </form>
}
