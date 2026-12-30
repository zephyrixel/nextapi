import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { Link, useParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Field } from '../../shared/ui/Field'
import { Notice } from '../../shared/ui/Notice'
import { Button } from '../../shared/ui/Button'

function KeyForm({ current }: { current?: Schema['KeyView'] }) {
  const { t } = useTranslation('keys')
  const workspace = useQuery({
    queryKey: ['getWorkspace'], queryFn: ({ signal }) => api('getWorkspace', {}, signal), gcTime: 0,
  })
  const [operation] = useState(() => crypto.randomUUID())
  const save = useMutation({
    mutationFn: async (form: FormData) => {
      const body = {
        label: String(form.get('label')).trim(),
        group_ids: [String(form.get('group'))],
        address_policy: String(form.get('addresses')).split(/[\s,]+/).filter(Boolean),
      }
      const header = { 'Idempotency-Key': operation }
      if (!current) return api('createKey', { header, body })
      await api('updateKey', {
        path: { id: current.id }, header: { ...header, 'If-Match': JSON.stringify(current.revision) }, body,
      })
      location.assign('/keys')
    },
    gcTime: 0,
  })
  if (save.data) return <section className="grid min-w-0 gap-3">
    <p role="status">{t(save.data.delivery ? 'copyNow' : 'alreadyIssued')}</p>
    {save.data.delivery && <code className="block select-all rounded-control bg-canvas p-4 break-all">{save.data.delivery}</code>}
    <Button intent="secondary" label={t('done')} onClick={() => location.replace('/keys')} />
  </section>
  if (!workspace.data) return <p role="status">{t(workspace.isPending ? 'loading' : 'unavailable', { ns: 'app' })}</p>
  if (!workspace.data.groups.length) return <p>{t('noGroup')}</p>
  return <form className="grid min-w-0 gap-4" onSubmit={event => {
    event.preventDefault()
    save.mutate(new FormData(event.currentTarget))
  }}>
    <Field label={t('label')} required control={
      <input className="control" name="label" maxLength={128} defaultValue={current?.label} />
    } />
    <Field label={t('group')} required control={
      <select className="control" name="group" defaultValue={current?.group_ids[0]}>
        {workspace.data.groups.map(group => <option key={group.id} value={group.id}>{group.name} · {group.platform}</option>)}
      </select>
    } />
    <Field label={t('networks')} hint={t('policy')} control={
      <textarea className="control" rows={3} name="addresses" defaultValue={current?.address_policy.join('\n')} />
    } />
    <Button intent="primary" type="submit" busy={save.isPending} label={t(current ? 'save' : 'create')} />
    {save.isError && <Notice kind="danger" title={t('failed')} />}
  </form>
}

export function KeyList() {
  const { t } = useTranslation('keys')
  const keys = useQuery({ queryKey: ['listKeys'], queryFn: ({ signal }) => api('listKeys', {}, signal), gcTime: 0 })
  const revoke = useMutation({
    mutationFn: (key: Schema['KeyView']) => api('revokeKey', {
      path: { id: key.id }, header: { 'Idempotency-Key': crypto.randomUUID(), 'If-Match': JSON.stringify(key.revision) },
    }),
    onSettled: () => { void keys.refetch() },
  })
  return <div className="grid min-w-0 items-start gap-5 lg:grid-cols-2">
    <section className="panel grid min-w-0 gap-5">
      <h1 className="page-title">{t('title')}</h1>
      <Link to="/dashboard" className="text-action underline">{t('back')}</Link>
      {keys.isPending && <p role="status">{t('loading', { ns: 'app' })}</p>}
      {(keys.isError || revoke.isError) && <Notice kind="danger" title={t('failed')} />}
      {keys.data?.items.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
      {keys.data?.items.map(key => <article key={key.id} className="grid min-w-0 gap-2 border-t border-subtle pt-4">
        <h2 className="font-semibold break-all">{key.label} · #{key.id}</h2>
        <p className="text-sm break-all text-secondary">{key.address_policy.join(', ') || t('any')}</p>
        {key.active ? <div className="flex flex-wrap items-center justify-between gap-3">
          <Link to={'/keys/' + key.id} className="text-action underline">{t('edit')}</Link>
          <Button intent="danger" label={t('revoke')} disabled={revoke.isPending}
            onClick={() => { if (window.confirm(t('confirm', { name: key.label }))) revoke.mutate(key) }} />
        </div> : <p>{t('inactive')}</p>}
      </article>)}
    </section>
    <section className="panel grid min-w-0 gap-4">
      <h2 className="text-lg font-semibold">{t('create')}</h2>
      <KeyForm />
      <p className="text-secondary">{t('endpoint')}</p>
      <code className="select-all break-all">{location.origin}/v1</code>
    </section>
  </div>
}

export function KeyEditor() {
  const { t } = useTranslation('keys')
  const { id = '' } = useParams()
  const key = useQuery({ queryKey: ['getKey', id], queryFn: ({ signal }) => api('getKey', { path: { id } }, signal), gcTime: 0 })
  return <section className="panel mx-auto grid max-w-lg gap-4">
    <h1 className="page-title">{t('edit')}</h1>
    {key.data ? <KeyForm key={key.data.id + '/' + key.data.revision} current={key.data} /> :
      <p role="status">{t(key.isPending ? 'loading' : 'unavailable', { ns: 'app' })}</p>}
    <Link to="/keys" className="text-action underline">{t('title')}</Link>
  </section>
}
