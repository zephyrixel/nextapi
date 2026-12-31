import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { FilterSheet, useNarrowScreen } from '@/shared/ui/FilterSheet'
import { callFilters, historyLink, statuses, type CallFilters } from './window'

function utc(date?: string) {
  return date ? new Date(date).toISOString().slice(0, -1) : ''
}

function statusKey(key: string) {
  return key === 'running' || key === 'waiting' ? key : 'billing.' + key
}

function FilterForm({ filters, close }: { filters: CallFilters; close: () => void }) {
  const { t } = useTranslation('usage')
  const workspace = useRead('getWorkspace', {})
  const groups = workspace.isSuccess ? workspace.data.groups : []
  const navigate = useNavigate()
  const [error, setError] = useState(false)
  return <form className="grid gap-3 md:grid-cols-2 xl:grid-cols-3" onSubmit={event => {
    event.preventDefault()
    const values = new URLSearchParams()
    new FormData(event.currentTarget).forEach((value, field) => {
      if (!value || (field === 'limit' && value === '50')) return
      if (field === 'from' || field === 'to') {
        // Keep the workspace watermark at server precision until the user edits it.
        const normalized = new Date(value + 'Z').toISOString()
        values.set(field, normalized === utc(filters[field]) + 'Z' ? filters[field] ?? normalized : normalized)
      } else values.set(field, String(value))
    })
    const next = callFilters(values)
    if (next.from && next.to && Date.parse(next.from) >= Date.parse(next.to)) {
      setError(true)
      return
    }
    close()
    void navigate(historyLink(next))
  }}>
    {(['from', 'to'] as const).map(field => <Field key={field} label={t(field)}
      error={field === 'to' && error ? t('rangeError') : ''} control={
        <Input type="datetime-local" step="any" name={field} defaultValue={utc(filters[field])} />
      } />)}
    <Field label={t('group')} control={
      <select className="control" name="group_id" defaultValue={filters.group_id || ''}>
        <option value="">{t('any')}</option>
        {filters.group_id && !groups.some(group => group.id === filters.group_id) &&
          <option value={filters.group_id}>#{filters.group_id}</option>}
        {groups.map(group => <option key={group.id} value={group.id}>{group.name}</option>)}
      </select>
    } />
    <Field label={t('model')} control={<Input name="model" defaultValue={filters.model} />} />
    <Field label={t('settlement')} control={
      <select className="control" name="status" defaultValue={filters.status}>
        <option value="">{t('any')}</option>
        {statuses.map(key => <option key={key} value={key}>{t(statusKey(key))}</option>)}
      </select>
    } />
    <Field label={t('limit')} control={<Input type="number" name="limit" min={1} max={100} defaultValue={filters.limit ?? 50} required />} />
    {workspace.isError && <Button intent="secondary" label={t('retryGroups')} onClick={() => void workspace.refetch()} />}
    <div className="flex flex-wrap gap-2 md:col-span-2">
      <Button type="submit" intent="primary" label={t('apply')} />
      <Button intent="secondary" label={t('reset')} onClick={() => { close(); void navigate('/usage') }} />
    </div>
  </form>
}

export function Filters({ filters }: { filters: CallFilters }) {
  const { t } = useTranslation('usage')
  const [open, setOpen] = useState(false)
  const navigate = useNavigate()
  const form = <FilterForm key={historyLink(filters)} filters={filters} close={() => setOpen(false)} />
  if (!useNarrowScreen()) return <div className="panel">{form}</div>

  const { from, to, group_id, model, status, limit } = filters
  const active = [
    from && [t('from'), utc(from).replace('T', ' ')],
    to && [t('to'), utc(to).replace('T', ' ')],
    group_id && [t('group'), '#' + group_id],
    model && [t('model'), model],
    status && [t('settlement'), t(statusKey(status))],
    limit && [t('limit'), limit],
  ].filter(Boolean)
  return <div className="grid min-w-0 gap-2">
    <FilterSheet open={open} onOpenChange={setOpen} title={t('filters')} description={t('range')}>
      {form}
    </FilterSheet>
    {!!active.length && <div className="flex flex-wrap items-center gap-2 text-sm">
      {active.map(item => item && <span className="rounded-control bg-muted px-2 py-1" key={item[0]}>{item.join(' · ')}</span>)}
      <button type="button" className="min-h-touch underline" onClick={() => void navigate('/usage')}>{t('reset')}</button>
    </div>}
  </div>
}
