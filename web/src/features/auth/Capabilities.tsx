import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { profiles } from '@/api/generated/profiles'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { RequestStatus } from '@/shared/ui/RequestStatus'

export function Capabilities() {
  const { t } = useTranslation('auth')
  const [operation, setOperation] = useState('chat')
  const [selected, setSelected] = useState('')
  const workspace = useRead('getWorkspace', {})
  const groups = workspace.isSuccess ? workspace.data.groups : []
  const group = groups.find(g => g.id === selected) ?? groups[0]
  const catalog = useRead('capabilities', { query: { operation, group_id: group?.id ?? '' } }, !!group)
  if (!group) return workspace.isSuccess ? <p>{t('app:empty')}</p> : <>
    <RequestStatus state={workspace} />
    {workspace.isError && <Button label={t('retry')} intent="secondary" onClick={() => void workspace.refetch()} />}
  </>
  return <>
    <div className="grid gap-3 sm:grid-cols-2">
      <Field label={t('group')} control={
        <select className="control" value={group.id} onChange={e => setSelected(e.target.value)}>
          {groups.map(g => <option key={g.id} value={g.id}>{g.name} · {g.platform} · ×{g.price_factor}</option>)}
        </select>
      } />
      <Field label={t('operation')} control={
        <select className="control" value={operation} onChange={e => setOperation(e.target.value)}>
          {Object.keys(profiles).map(op => <option key={op}>{op}</option>)}
        </select>
      } />
    </div>
    <RequestStatus state={catalog} />
    {catalog.isError && <Button label={t('retry')} intent="secondary" onClick={() => void catalog.refetch()} />}
    {catalog.isSuccess && !catalog.data.entries.length && <p>{t('app:empty')}</p>}
    {catalog.isSuccess && catalog.data.entries.map(entry => <details key={JSON.stringify(entry)} className="border-t pt-3">
      <summary className="min-h-row cursor-pointer font-medium">
        {entry.models.join(', ')} · {entry.platform} · {entry.access_mode} · {entry.billable ? t('billable') : t('unpriced')}
      </summary>
      <div className="grid gap-2 py-2 text-sm">
        <p>{t('protocols')} · {entry.protocols.join(' / ')}</p>
        <p>{t('transports')} · {entry.transports.join(' / ')}</p>
        <p>{t('requiredFields')} · {entry.required_fields.join(', ')}</p>
        {!!entry.optional_fields.length && <p>{t('optionalFields')} · {entry.optional_fields.join(', ')}</p>}
        {entry.limits.map(limit => <p key={limit.dimension}>{limit.dimension} · {limit.value} {limit.unit}</p>)}
        {!!entry.exclusions.length && <p>{t('exclusions')} · {entry.exclusions.join(', ')}</p>}
        {entry.billable && operation === 'chat' && entry.models.map(model =>
          <Link key={model} to="/chat" state={{ group: group.id, model }}>{t('openChat', { model })}</Link>)}
      </div>
    </details>)}
    <div className="flex flex-wrap items-center gap-4">
      <Link className="primary-link" to="/keys?create=1" state={{ group: group.id }}>{t('createKey')}</Link>
      <Link to="/dashboard">{t('dashboard')}</Link>
    </div>
  </>
}
