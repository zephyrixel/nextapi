import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { profiles } from '@/api/generated/profiles'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Notice } from '@/shared/ui/Notice'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { useSubmitBatch } from './queries'

export function JobCreate() {
  const { t } = useTranslation('jobs')
  const keys = useRead('listKeys', {})
  const grants = keys.isSuccess ? keys.data.items.filter(key => key.active && key.group_ids.length === 1 &&
    (!key.expires_at || Date.parse(key.expires_at) > Date.now())) : []
  const [grant, setGrant] = useState('')
  const group = grants.find(key => key.id === grant)?.group_ids[0]
  const catalog = useRead('capabilities', { query: { operation: 'images', group_id: group ?? '' } }, !!group)
  const choices = catalog.isSuccess ? catalog.data.entries.filter(entry =>
    entry.operation === 'images' && entry.billable && (entry.access_mode === 'oauth' || entry.access_mode === 'local')
    && profiles.images.some(profile => profile.required.every(field => entry.required_fields.includes(field))
      && profile.transports.some(transport => entry.transports.includes(transport)))) : []
  const models = [...new Set(choices.flatMap(entry => entry.models))]
  const [selected, setSelected] = useState('')
  const model = models.includes(selected) ? selected : models[0]
  const batch = choices.some(entry => model && entry.models.includes(model) && entry.access_mode === 'oauth')
  const create = useSubmitBatch()
  const error = create.data?.error
  const check = create.data?.check
  const issue = (field: string) => error?.field_errors?.some(e => e.field === field || e.field === 'request.' + field)
    ? t('invalid') : ''
  const ready = !!group && !!model && !keys.isFetching && !catalog.isFetching && !create.isPending && !check
  return <div className="mx-auto grid max-w-2xl gap-4">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <h1 className="page-title">{t('new')}</h1>
      <Link to="/jobs">{t('back')}</Link>
    </header>
    <form className="panel grid gap-4" onChange={() => { if (error) create.reset() }}
      onSubmit={event => {
        event.preventDefault()
        if (!ready || !model) return
        const values = new FormData(event.currentTarget)
        create.mutate({ grant_id: grant, request: {
          model, prompt: String(values.get('prompt')).trim(), n: batch ? Number(values.get('count')) : 1,
        } })
      }}>
      <RequestStatus state={keys} />
      {group && <RequestStatus state={catalog} />}
      {(keys.isError || catalog.isError) && <Button intent="secondary" label={t('retry')}
        onClick={() => void (keys.isError ? keys : catalog).refetch()} />}
      {keys.isSuccess && !grants.length && <Notice kind="info" title={t('noKey')}
        action={<Link to="/keys?create=1">{t('createKey')}</Link>} />}
      {error && <div role="alert" tabIndex={-1} className="text-destructive">
        <p>{t('invalid')}</p><code className="select-all">{error.request_id}</code>
        {error.retry_after_ms != null && <p>{t('wait', { seconds: Math.ceil(error.retry_after_ms / 1000) })}</p>}
      </div>}
      {create.isError && <RequestStatus state={create} />}
      {check && <Notice kind="warning" title={t('uncertain')}
        action={<Button intent="secondary" label={t('verify')} onClick={() => create.mutate({ check })} />} />}
      <fieldset className="grid min-w-0 gap-4" disabled={create.isPending || !!check}>
        <Field label={t('grant')} error={issue('grant_id')} control={<select className="control" required value={group ? grant : ''}
          onChange={e => { setGrant(e.target.value); setSelected('') }}>
          <option value="">{t('choose')}</option>
          {grants.map(item => <option key={item.id} value={item.id}>{item.label} · #{item.id}</option>)}
        </select>} />
        {catalog.isSuccess && !models.length && <p role="status">{t('noModel')}</p>}
        <Field label={t('model')} error={issue('model')} control={<select className="control" value={model ?? ''}
          onChange={e => setSelected(e.target.value)} disabled={!models.length} required>
          {models.map(value => <option key={value}>{value}</option>)}
        </select>} />
        <Field label={t('prompt')} hint={t('promptHelp')} error={issue('prompt')} control={
          <textarea className="control" rows={5} name="prompt" maxLength={4096} required onInput={e => {
            const value = e.currentTarget.value
            const valid = value.trim() && !/\p{Cc}/u.test(value) && new TextEncoder().encode(value).length <= 4096
            e.currentTarget.setCustomValidity(valid ? '' : t('promptHelp'))
          }} />
        } />
        <Field label={t(batch ? 'count' : 'single')} hint={t('billing')} error={issue('n')} control={
          <Input key={batch ? 'batch' : 'single'} required readOnly={!batch} name="count" type="number"
            min={1} max={batch ? 4 : 1} defaultValue={1} />
        } />
      </fieldset>
      <Button type="submit" intent="primary" disabled={!ready} busy={create.isPending} label={t('submit')} />
    </form>
  </div>
}
