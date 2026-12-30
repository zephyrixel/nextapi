import { useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useRevalidator } from 'react-router'
import type { Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Notice } from '@/shared/ui/Notice'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { Confirm } from './Confirm'
import { External } from './External'
import { Notifications } from './Notifications'
import { Organization } from './Organization'
import { useProfileCommand } from './profileCommand'

function PersonalInfo({ user, refresh }: { user: Schema['Me']; refresh: () => void }) {
  const { t } = useTranslation('auth')
  const rename = useProfileCommand(refresh)
  return <form className="panel grid min-w-0 gap-3" onChange={() => {
    if (rename.isSuccess || rename.isError) rename.reset()
  }} onSubmit={event => {
    event.preventDefault()
    if (rename.isPending || rename.isSuccess) return
    const form = new FormData(event.currentTarget)
    rename.mutate({ action: 'rename', profile: {
      display_name: String(form.get('name')).trim(), avatar: String(form.get('avatar')).trim(),
    } })
  }}>
    <h2 className="text-lg font-semibold">{t('personalInfo')}</h2>
    {user.avatar && <img className="size-14 rounded-full object-cover" referrerPolicy="no-referrer" src={user.avatar} alt="" />}
    <fieldset disabled={rename.isPending} className="grid min-w-0 gap-3">
      <Field label={t('displayName')} control={
        <Input defaultValue={user.display_name} maxLength={128} pattern=".*\S.*" name="name" required />
      } />
      <Field label={t('avatar')} control={
        <Input defaultValue={user.avatar ?? ''} type="url" pattern="https://.+" maxLength={512} name="avatar" />
      } />
    </fieldset>
    <Button intent="primary" type="submit" busy={rename.isPending} disabled={rename.isSuccess} label={t('save')} />
    {rename.isError && <Notice kind="danger" title={t(rename.error.message === 'unknown' ? 'uncertain' : 'profileError')} />}
    {rename.isSuccess && <p role="status">{t('saved')}</p>}
  </form>
}

function Identities() {
  const { t } = useTranslation('auth')
  const linked = useRead('linkedIdentities', {})
  const otp = useRef<HTMLInputElement>(null)
  const unlink = useProfileCommand(() => void linked.refetch())
  return <section className="panel grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('identities')}</h2>
    <RequestStatus state={linked} />
    {linked.isError && <Button intent="secondary" label={t('retry')} onClick={() => void linked.refetch()} />}
    {linked.isSuccess && <>
      {linked.data.length ? <Field label={t('otp')} control={<Input ref={otp} inputMode="numeric" autoComplete="one-time-code" />} />
        : <p className="text-sm text-muted-foreground">{t('app:empty')}</p>}
      {linked.data.map(name => <div className="flex flex-wrap items-center justify-between gap-2" key={name}>
        <p>{t('linked', { name })}</p>
        <Confirm label={t('unlink', { name })} description={t('confirmUnlink', { name })}
          busy={unlink.isPending || linked.isFetching} onConfirm={() => {
            unlink.mutate({ action: 'unlink', provider: name, otp: otp.current?.value.trim() ?? '' })
            if (otp.current) otp.current.value = ''
          }} />
      </div>)}
      {unlink.isError && <Notice kind="danger" title={t(unlink.error.message === 'unknown' ? 'uncertain' : 'keepLogin')} />}
      <External purpose="bind" linked={linked.data} />
    </>}
  </section>
}

export function Profile() {
  const { t } = useTranslation('auth')
  const me = useRead('currentUser', {})
  const { revalidate } = useRevalidator()
  return <>
    <header className="flex flex-wrap items-center justify-between gap-3">
      <h1 className="page-title">{t('profile')}</h1>
      <Link to="/security">{t('security')}</Link>
    </header>
    <RequestStatus state={me} />
    {me.isError && <Button label={t('retry')} intent="secondary" onClick={() => void me.refetch()} />}
    {me.isSuccess && <div className="grid items-start gap-4 lg:grid-cols-2">
      <div className="grid min-w-0 gap-4">
        <PersonalInfo user={me.data} refresh={() => { void me.refetch(); void revalidate() }} />
        <Organization />
      </div>
      <div className="grid min-w-0 gap-4">
        <Notifications />
        <Identities />
      </div>
    </div>}
  </>
}
