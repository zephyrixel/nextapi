import { useTranslation } from 'react-i18next'
import { useMutation } from '@tanstack/react-query'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Authenticator() {
  const { t } = useTranslation('auth')
  const status = useRead('authenticator', {})
  const mutation = useMutation({
    gcTime: 0,
    mutationFn: (body: Schema['FactorAction']) => api('configureAuthenticator', { body }),
    onSuccess: result => { if (!result.setup) location.replace('/login') },
  })
  if (!status.data) return <RequestStatus state={status} />
  const setup = mutation.data?.setup
  const action = status.data.enabled ? 'disable' : setup ? 'enable' : 'enroll'
  return <form className="grid min-w-0 gap-3" onSubmit={event => {
    event.preventDefault()
    const value = String(new FormData(event.currentTarget).get('proof'))
    mutation.mutate(action === 'enroll' ? { action, password: value } : { action, code: value })
  }}>
    {setup && <code className="select-all break-all">{setup}</code>}
    <Field label={t(action === 'enroll' ? 'password' : 'otp')} control={
      <input key={action} className="control" name="proof" type="password" required
        autoComplete={action === 'enroll' ? 'current-password' : 'one-time-code'} />
    } />
    <Button type="submit" busy={mutation.isPending} intent={action === 'disable' ? 'danger' : 'secondary'} label={t(action)} />
    <RequestStatus state={mutation} />
  </form>
}
