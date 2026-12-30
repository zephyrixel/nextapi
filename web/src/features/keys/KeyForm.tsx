import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'
import type { Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Notice } from '@/shared/ui/Notice'
import { Input } from '@/shared/ui/primitives/input'
import { draft, changes, expiry } from './draft'
import { useKeyCommand } from './queries'

type Key = Schema['KeyView']
type Props = {
  groups: Schema['Membership'][]
  current?: Key
  tag?: string | undefined
  close: () => void
}

function Compare({ original, latest }: { original: Key; latest: Key }) {
  const { t } = useTranslation('keys')
  return <div className="grid gap-2 text-sm">
    <p role="alert" className="text-warning">{t('conflict')}</p>
    {[original, latest].map((item, i) => <div key={item.revision} className="border-l-2 pl-3">
      <strong>{t(i ? 'latest' : 'original')} · {item.label}</strong>
      <p>#{item.group_ids.join(', ')} · {item.quota?.amount ?? t('unlimited')} · {item.expires_at ?? t('never')}</p>
      <p>{item.address_policy.join(', ') || t('any')}</p>
    </div>)}
  </div>
}

export function KeyForm({ groups, current, tag, close }: Props) {
  const { t } = useTranslation('keys')
  const { state } = useLocation()
  const [original] = useState(current)
  const [unchanged, setUnchanged] = useState(false)
  const [accepted, setAccepted] = useState('')
  const save = useKeyCommand(current?.id)
  const result = save.data
  const error = result?.status === 'rejected' ? result.error : undefined
  const issue = (field: string) => error?.field_errors?.some(e => e.field === field) ? t('invalid') : ''
  const conflict = current?.revision !== original?.revision
  const locked = save.isPending || result?.status === 'unknown'
  const reset = save.reset
  useEffect(() => {
    window.addEventListener('pagehide', reset)
    return () => window.removeEventListener('pagehide', reset)
  }, [reset])
  if (result?.status === 'saved') return <section className="grid min-w-0 gap-3">
    <p role="status">{t(original ? 'app:saved' : result.delivery ? 'copyNow' : 'alreadyIssued')}</p>
    {result.delivery && <code className="block select-all rounded-control bg-muted p-4 break-all">{result.delivery}</code>}
    <Button intent="secondary" label={t('done')} onClick={() => { reset(); close() }} />
    {!original && result.id && <Link to={'/keys/' + encodeURIComponent(result.id)}>{t('metadata')}</Link>}
  </section>
  if (!groups.length) return <p>{t('noGroup')}</p>
  return <form className="grid gap-4" onChange={() => {
    setUnchanged(false)
    if (error || save.isError) reset()
  }} onSubmit={event => {
    event.preventDefault()
    if (locked) return
    const body = draft(new FormData(event.currentTarget))
    if (!original) return save.mutate({ action: 'create_key', body })
    if (!current || !tag || (conflict && accepted !== current.revision)) return
    const patch = changes(original, body)
    if (!Object.keys(patch).length) return setUnchanged(true)
    save.mutate({ action: 'update_key', tag, id: original.id, body: patch })
  }}>
    {save.isPending && <p role="status">{t('pending')}</p>}
    {error && <div role="alert" tabIndex={-1} className="text-sm text-destructive">
      <p>{t('failed')}</p>
      {error.request_id && <code className="select-all">{error.request_id}</code>}
      {error.retry_after_ms != null && <p>{t('wait', { seconds: Math.ceil(error.retry_after_ms / 1000) })}</p>}
    </div>}
    {save.isError && <Notice kind="danger" title={t('failed')} />}
    {result?.status === 'unknown' && <Notice kind="warning" title={t('unknown')} action={
      <Button intent="secondary" label={t('check')} onClick={() => save.mutate({ action: result.action, check: result.operation })} />
    } />}
    {conflict && current && original && <Compare original={original} latest={current} />}
    <fieldset disabled={locked} className="grid min-w-0 gap-3">
      <Field label={t('label')} error={issue('label')} control={
        <Input name="label" required maxLength={128} pattern=".*\S.*" defaultValue={original?.label} />
      } />
      <Field label={t('group')} error={issue('group_ids')} control={
        <select className="control" name="group_ids" required defaultValue={original?.group_ids[0] ?? state?.group ?? ''}>
          <option value="">{t('select')}</option>
          {groups.map(group => <option key={group.id} value={group.id}>{group.name} · {group.platform} · ×{group.price_factor}</option>)}
        </select>
      } />
      <Field label={t('quota')} hint={t('quotaHelp')} error={issue('quota')} control={
        <Input name="quota" inputMode="decimal" pattern="[0-9]+(\.[0-9]{1,8})?" defaultValue={original?.quota?.amount ?? ''} />
      } />
      <Field label={t('expires')} hint={t('expiryHelp')} error={issue('expires_at')} control={
        <Input name="expires_at" type="datetime-local" step={1} defaultValue={expiry(original?.expires_at)}
          min={original ? undefined : expiry(new Date().toISOString())} />
      } />
      <Field label={t('networks')} hint={t('policy')} error={issue('address_policy')} control={
        <textarea className="control" name="address_policy" rows={3} defaultValue={original?.address_policy.join('\n')} />
      } />
      {conflict && current && <label className="flex items-center gap-2">
        <input type="checkbox" checked={accepted === current.revision} required
          onChange={e => setAccepted(e.target.checked ? current.revision : '')} />{t('accept')}
      </label>}
    </fieldset>
    {unchanged && <p role="status">{t('unchanged')}</p>}
    <div className="flex flex-wrap gap-2">
      <Button intent="primary" type="submit" busy={save.isPending} disabled={locked || (!!current && !tag)}
        label={t(current ? 'save' : 'create')} />
      <Button intent="secondary" disabled={save.isPending} label={t('cancel')} onClick={close} />
    </div>
  </form>
}
