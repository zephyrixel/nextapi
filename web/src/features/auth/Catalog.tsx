import { profiles } from '../../api/generated/profiles'
import { useState } from 'react'
import { Link } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useRead } from '../../api/useRead'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Catalog() {
  const { t } = useTranslation('auth')
  const [operation, setOperation] = useState('chat')
  const [selected, setSelected] = useState('')
  const site = useRead('publicContent', {})
  const workspace = useRead('getWorkspace', {})
  const groups = workspace.data?.groups ?? []
  const group = groups.find(g => g.id === selected) ?? groups[0]
  const catalog = useRead('capabilities', { query: { ...(group && { group_id: group.id }), operation } }, !!group)
  return <section className="panel mx-auto grid max-w-3xl gap-4">
    <h1 className="page-title">{t('models')}</h1>
    {site.data?.prices.map((r, i) => <article className="grid gap-1 break-words" key={i}>
      <strong>{r.model} · {r.platform}</strong><span>{r.price} USD / {r.denominator} {r.dimension}</span>
    </article>)}
    {workspace.isError ? <Link className="text-action underline" to="/login">{t('signIn')}</Link> : <RequestStatus state={workspace} />}
    {workspace.isSuccess && !group && <p>{t('empty', { ns: 'app' })}</p>}
    {group && <>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t('group')} control={
          <select className="control" value={group.id} onChange={e => setSelected(e.target.value)}>
            {groups.map(g => <option key={g.id} value={g.id}>{g.name} · ×{g.price_factor}</option>)}
          </select>
        } />
        <Field label={t('operation')} control={
          <select className="control" value={operation} onChange={e => setOperation(e.target.value)}>
            {Object.keys(profiles).map(op => <option key={op}>{op}</option>)}
          </select>
        } />
      </div>
      <RequestStatus state={catalog} />
      {catalog.data?.entries.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
      {catalog.data?.entries.map(entry => <article key={entry.models.join(',') + entry.transports.join(',')}
        className="grid gap-1 break-all border-t border-subtle pt-3">
        <h2 className="font-semibold">{entry.models.join(', ')} · {entry.platform}</h2>
        <p>{entry.transports.join(' / ')} · {entry.billable ? t('billable') : t('unpriced')}</p>
        {entry.limits.map(l => <p key={l.dimension}>{l.dimension} · {l.value} {l.unit}</p>)}
        <p>{t('requiredFields')} · {entry.required_fields.join(', ')}</p>
        {!!entry.optional_fields.length && <p>{t('optionalFields')} · {entry.optional_fields.join(', ')}</p>}
      </article>)}
      <Link className="text-action underline" to="/dashboard">{t('dashboard')}</Link>
    </>}
  </section>
}
