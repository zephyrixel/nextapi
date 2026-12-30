import { Organization } from './Organization'
import { Notifications } from './Notifications'
import { Passkeys } from './Passkeys'
import { Authenticator } from './Authenticator'
import { useMutation, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { Notice } from '../../shared/ui/Notice'

export function Profile() {
  const { t } = useTranslation('auth')
  const me = useQuery({ queryKey: ['currentUser'], queryFn: ({ signal }) => api('currentUser', {}, signal), gcTime: 0 })
  const linked = useQuery({ queryKey: ['linkedIdentities', me.data?.id], queryFn: ({ signal }) =>
    api('linkedIdentities', {}, signal), enabled: me.isSuccess, gcTime: 0 })
  const rename = useMutation({
    mutationFn: ({ display_name, avatar }: { display_name: string; avatar: string }) => api('updateProfile', {
      header: { 'Idempotency-Key': crypto.randomUUID() }, body: { display_name, avatar },
    }),
    onSuccess: () => { void me.refetch() },
  })
  const unlink = useMutation({
    mutationFn: (provider: string) => api('unlinkIdentity', {
      header: { 'Idempotency-Key': crypto.randomUUID() }, path: { provider },
    }),
    onSuccess: () => { void linked.refetch() },
  })
  if (!me.data) return <p role="status">{t(me.isPending ? 'loading' : 'unavailable', { ns: 'app' })}</p>
  return <section className="panel mx-auto grid max-w-lg gap-5">
    <h1 className="page-title">{t('profile')}</h1>
    <form className="grid gap-3" onSubmit={e => {
      e.preventDefault()
      const fields = new FormData(e.currentTarget)
      rename.mutate({ display_name: String(fields.get('name')), avatar: String(fields.get('avatar')) })
    }}>
      <Field label={t('displayName')} required control={
        <input className="control" defaultValue={me.data.display_name} maxLength={128} name="name" />
      } />
      {me.data.avatar && <img className="size-14 rounded-full object-cover" referrerPolicy="no-referrer" alt="" src={me.data.avatar} />}
      <Field label={t('avatar')} control={<input type="url" name="avatar" className="control" defaultValue={me.data.avatar ?? ''} />} />
      <Button type="submit" intent="primary" label={t('save')} busy={rename.isPending} />
      {rename.isSuccess && <p role="status">{t('saved')}</p>}
    </form>
    {linked.data?.map(name => <Button key={name} intent="secondary" label={t('unlink', { name })}
      disabled={unlink.isPending} onClick={() => { if (window.confirm(t('confirmUnlink', { name }))) unlink.mutate(name) }} />)}
    {unlink.isError && <Notice kind="danger" title={t('keepLogin')} />}
    {(rename.isError || linked.isError) && <Notice kind="danger" title={t('failed')} />}
    <Link to="/security" className="text-action underline">{t('security')}</Link>
    <Link to="/auth/callback" className="text-action underline">{t('workspace')}</Link>
  </section>
}

export function Security() {
  const { t } = useTranslation('auth')
  const change = useMutation({
    mutationFn: (form: FormData) => api('changePassword', {
      header: form.get('otp') ? { 'X-Authenticator-Code': String(form.get('otp')) } : {}, body: {
      current_password: String(form.get('current')), new_password: String(form.get('next')),
    } }),
    onSuccess: () => location.replace('/login'),
    gcTime: 0,
  })
  const logout = useMutation({
    mutationFn: () => api('endAllSessions', {}),
    onSuccess: () => location.replace('/login'),
  })
  return <section className="panel mx-auto grid max-w-md gap-5">
    <h1 className="page-title">{t('security')}</h1>
    <form className="grid gap-4" onSubmit={e => {
      e.preventDefault()
      change.mutate(new FormData(e.currentTarget))
    }}>
      <Field label={t('password')} required control={
        <input className="control" type="password" name="current" autoComplete="current-password" maxLength={256} />
      } />
      <Field label={t('newPassword')} hint={t('length')} required control={
        <input className="control" type="password" name="next" autoComplete="new-password" minLength={12} maxLength={256} />
      } />
      <Field label={t('otp')} control={<input className="control" name="otp" autoComplete="one-time-code" inputMode="numeric" />} />
      <Button type="submit" intent="primary" label={t('changePassword')} busy={change.isPending} />
    </form>
    <Authenticator />
    <Passkeys />
    <Notifications />
    <Organization />
    <Link to="/mcp" className="text-action underline">{t('mcp')}</Link>
    <Button intent="danger" label={t('logoutAll')} busy={logout.isPending} onClick={() => logout.mutate()} />
    {(change.isError || logout.isError) && <Notice kind="danger" title={t('failed')} />}
    <Link to="/profile" className="text-action underline">{t('profile')}</Link>
  </section>
}

export { Delegations, Authorize } from './Delegations'
