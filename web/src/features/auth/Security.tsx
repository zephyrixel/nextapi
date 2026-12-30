import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { NewPassword } from './NewPassword'
import { Authenticator } from './Authenticator'
import { Confirm } from './Confirm'
import { Passkeys } from './Passkeys'

function Password() {
  const { t } = useTranslation('auth')
  const change = useMutation({
    mutationFn: (form: FormData) => api('changePassword', {
      header: form.get('otp') ? { 'X-Authenticator-Code': String(form.get('otp')) } : {},
      body: { current_password: String(form.get('current')), new_password: String(form.get('password')) },
    }),
    onSuccess: () => location.replace('/login'),
    gcTime: 0, retry: false,
  })
  return <form className="panel grid min-w-0 gap-3" onSubmit={event => {
    event.preventDefault()
    if (!change.isPending) change.mutate(new FormData(event.currentTarget))
  }}>
    <h2 className="text-lg font-semibold">{t('loginMethods')}</h2>
    <Field label={t('password')} control={
      <Input type="password" name="current" autoComplete="current-password" required maxLength={256} />
    } />
    <NewPassword />
    <Field label={t('otp')} control={<Input name="otp" autoComplete="one-time-code" inputMode="numeric" />} />
    <Button type="submit" intent="primary" label={t('changePassword')} busy={change.isPending} />
    <RequestStatus state={change} />
    <Link to="/profile">{t('identities')}</Link>
  </form>
}

function Sessions() {
  const { t } = useTranslation('auth')
  const logout = useMutation({
    mutationFn: (all: boolean) => all ? api('endAllSessions', {}) : api('endSession', {}),
    onSuccess: () => location.replace('/login'),
  })
  return <section className="panel grid gap-3">
    <h2 className="text-lg font-semibold">{t('sessions')}</h2>
    <div className="flex flex-wrap gap-3">
      <Button intent="secondary" label={t('logout')} disabled={logout.isPending} onClick={() => logout.mutate(false)} />
      <Confirm label={t('logoutAll')} description={t('logoutHint')} busy={logout.isPending} onConfirm={() => logout.mutate(true)} />
    </div>
    <RequestStatus state={logout} />
  </section>
}

export function Security() {
  const { t } = useTranslation('auth')
  return <>
    <header className="flex flex-wrap items-center justify-between gap-3">
      <h1 className="page-title">{t('security')}</h1>
      <Link to="/mcp">{t('mcp')}</Link>
    </header>
    <div className="grid items-start gap-4 lg:grid-cols-2">
      <div className="grid min-w-0 gap-4">
        <Password />
        <Authenticator />
      </div>
      <Passkeys />
    </div>
    <Sessions />
  </>
}
