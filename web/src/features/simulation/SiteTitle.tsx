import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, request } from '../../api/http'
import { Field } from '../../shared/ui/Field'
import { Button } from '../../shared/ui/Button'
import { intent } from './shared'

export function SiteTitle({ owner, editable }: { owner: string; editable: boolean }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const queryKey = ['site', owner]
  const path = { section: 'site' } as const
  const site = useQuery({ queryKey, queryFn: ({ signal }) => api('getSettings', { path }, signal) })
  const [draft, setDraft] = useState<{ value: string; revision: string }>()
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState(false)
  const title = site.data?.fields.find(f => f.name === 'title')
  if (site.isError && !site.data) return <p role="alert">{t('failed')}</p>
  if (!site.data || title?.kind !== 'value' || typeof title.value !== 'string') return null
  const revision = site.data.revision
  const conflict = draft && draft.revision !== revision
  return (
    <form className="panel grid gap-3" onSubmit={async event => {
      event.preventDefault()
      if (!editable || !draft || conflict || saving) return
      setSaving(true)
      setError(false)
      const result = await request('updateSettings', {
        path, header: { ...intent(), 'If-Match': '"'+draft.revision+'"' },
        body: { fields: [{ name: 'title', change: { mode: 'set', value: draft.value } }] },
      })
      if (result.kind === 'success') {
        cache.setQueryData(queryKey, result.data)
        setDraft(undefined)
      } else if (result.kind === 'rejected' && result.status === 412) {
        const latest = await site.refetch()
        setError(latest.isError || latest.data?.revision === draft.revision)
      } else setError(true)
      setSaving(false)
    }}>
      <Field label={t('siteTitle')} control={
        <input className="control" value={draft?.value ?? title.value} readOnly={!editable || saving} required
          onChange={event => setDraft({ value: event.target.value, revision: draft?.revision ?? revision })} />
      } />
      {conflict && (
        <div className="grid gap-2">
          <p role="alert" className="wrap-anywhere">{t('conflict')} {title.value}</p>
          <Button intent="secondary" label={t('keepDraft')} onClick={() => setDraft({ ...draft, revision })} />
          <Button intent="secondary" label={t('discardDraft')} onClick={() => setDraft(undefined)} />
        </div>
      )}
      {error && <p role="alert">{t('unknown')}</p>}
      {editable && <Button intent="primary" type="submit" label={t('saveTitle')} busy={saving} disabled={!draft || conflict} />}
    </form>
  )
}
