import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { Notice } from '../../shared/ui/Notice'

function Limit({ id, group }: { id: string; group: string }) {
  const { t } = useTranslation('billing')
  const rate = useMutation({
    mutationFn: (body: Schema['RateChange']) => api('setGroupRpm', {
      path: { id, group }, header: { 'Idempotency-Key': crypto.randomUUID() }, body,
    }),
  })
  return <form className="flex flex-wrap items-end gap-2" onSubmit={e => {
    e.preventDefault()
    rate.mutate({ kind: 'set', rpm: Number(new FormData(e.currentTarget).get('rpm')) })
  }}>
    <Field label={t('rpm', { group })} required control={
      <input className="control" type="number" min={0} max={1000000} name="rpm" onInput={() => rate.reset()} />
    } />
    <Button intent="secondary" type="submit" label={t('set')} busy={rate.isPending} />
    <Button intent="secondary" label={t('default')} disabled={rate.isPending} onClick={() => rate.mutate({ kind: 'clear' })} />
    {rate.isSuccess && <p role="status">{t('saved')}</p>}
    {rate.isError && <p role="alert">{t('unavailable', { ns: 'app' })}</p>}
  </form>
}

export function UserManagement() {
  const { t } = useTranslation('billing')
  const [name, setName] = useState('')
  const [before, setBefore] = useState<string>()
  const users = useQuery({
    queryKey: ['searchUsers', name, before],
    queryFn: ({ signal }) => api('searchUsers', { query: { ...(name && { name }), ...(before && { before }) } }, signal),
    gcTime: 0,
  })
  const status = useMutation({
    mutationFn: (user: Schema['UserRow']) => api('setUserStatus', {
      path: { id: user.id }, body: { enabled: !user.enabled },
      header: { 'Idempotency-Key': crypto.randomUUID(), 'If-Match': JSON.stringify(user.revision) },
    }),
    onSettled: () => { void users.refetch() },
  })
  return <section className="panel mx-auto grid max-w-4xl gap-5">
    <h1 className="page-title">{t('users')}</h1>
    <form className="flex flex-wrap items-end gap-3" onSubmit={e => {
      e.preventDefault()
      setName(String(new FormData(e.currentTarget).get('name')).trim())
      setBefore(undefined)
    }}>
      <Field label={t('search')} control={<input className="control" type="search" name="name" maxLength={128} />} />
      <Button type="submit" intent="primary" label={t('apply')} busy={users.isFetching} />
    </form>
    {(users.isError || status.isError) && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
    {users.data?.items.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
    {users.data?.items.map(user => <article key={user.id} className="grid min-w-0 gap-3 border-t border-subtle pt-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="font-semibold break-all">{user.display_name} · #{user.id}</h2>
        <Button intent={user.enabled ? 'danger' : 'secondary'} label={t(user.enabled ? 'disabled' : 'enabled')}
          disabled={status.isPending} onClick={() => {
            if (!user.enabled || window.confirm(t('warning'))) status.mutate(user)
          }} />
      </div>
      <p className="text-sm text-secondary">{t('capacity', { count: user.capacity, rpm: user.rpm })}</p>
      {user.groups.map(group => <Limit key={group} group={group} id={user.id} />)}
    </article>)}
    {users.data?.next_cursor && <Button intent="secondary" label={t('more')}
      onClick={() => setBefore(users.data.next_cursor ?? undefined)} />}
  </section>
}
