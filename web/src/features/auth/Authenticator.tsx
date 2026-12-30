import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'

export function Authenticator() {
  const { t } = useTranslation('auth')
  const status = useRead('authenticator', {})
  const [setup, setSetup] = useState('')
  const mutation = useMutation({
    gcTime: 0, retry: false,
    mutationFn: (body: Schema['FactorAction']) => api('configureAuthenticator', { body }),
    onSuccess: result => {
      if (result.setup) setSetup(result.setup)
      else location.replace('/login')
    },
  })
  const action = status.data?.enabled ? 'disable' : setup ? 'enable' : 'enroll'
  return <section className="panel grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('authenticator')}</h2>
    <RequestStatus state={status} />
    {status.isError && <Button intent="secondary" label={t('retry')} onClick={() => void status.refetch()} />}
    {status.isSuccess && <form key={action} className="grid min-w-0 gap-3" onSubmit={event => {
      event.preventDefault()
      if (mutation.isPending) return
      const value = String(new FormData(event.currentTarget).get('proof'))
      mutation.mutate(action === 'enroll' ? { action, password: value } : { action, code: value })
      event.currentTarget.reset()
    }}>
      <p className="text-sm text-muted-foreground">{t(status.data.enabled ? 'factorOn' : setup ? 'factorSetup' : 'factorOff')}</p>
      {action === 'enable' && <code className="select-all break-all">{setup}</code>}
      <Field label={t(action === 'enroll' ? 'password' : 'factorCode')} control={action === 'enroll'
        ? <Input name="proof" type="password" required autoComplete="current-password" />
        : <Input name="proof" required autoComplete="one-time-code" inputMode="numeric" pattern="[0-9]{6}" />} />
      <Button type="submit" busy={mutation.isPending} intent={action === 'disable' ? 'danger' : 'secondary'} label={t(action)} />
      {action === 'enable' && <Button intent="secondary" label={t('cancel')} disabled={mutation.isPending}
        onClick={() => { setSetup(''); mutation.reset() }} />}
      <RequestStatus state={mutation} />
    </form>}
  </section>
}
