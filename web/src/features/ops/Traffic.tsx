import { lazy, Suspense, useState } from 'react'
import { Link, useLocation, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Choices, Clock, Command, Filters, PageHeader, ReadState, Records, Section, useResource } from './admin'
import { scalarParams } from './scalar'
import { Hourly } from './Hourly'

const Minutes = lazy(() => import('./Minutes'))
const keys = ['group_id','user_id','grant_id'] as const

export function UsageExplorer() {
  const { t } = useTranslation('ops')
  const { state } = useLocation()
  const [params, setParams] = useSearchParams()
  const [tab, setTab] = useState('hours')
  const group_id = params.get('group_id')
  const user_id = params.get('user_id')
  const grant_id = params.get('grant_id')
  const query = { ...group_id && { group_id }, ...user_id && { user_id }, ...grant_id && { grant_id } }
  const traffic = useResource('traffic', { query })
  const data = traffic.data
  const clean = new URLSearchParams()
  for (const key of keys) {
    const value = params.get(key)
    if (value && /^[1-9]\d*$/.test(value)) clean.set(key, value)
  }
  const origin = '/admin/usage' + (clean.size ? '?' + clean.toString() : '')
  return <>
    <PageHeader title={t('traffic')} description={data && <Clock value={data.as_of} />} />
    <Filters label={t('traffic')}><form className="grid items-end gap-3 sm:grid-cols-2 lg:grid-cols-[1fr_1fr_1fr_auto]" key={params.toString()} onSubmit={e => {
      e.preventDefault()
      const form = new FormData(e.currentTarget)
      const next = new URLSearchParams()
      for (const key of keys) if (form.get(key)) next.set(key, String(form.get(key)))
      setParams(next)
    }}>
      {keys.map(key => <Field key={key} label={t(key)} control={<Input name={key} defaultValue={params.get(key) ?? ''} inputMode="numeric" pattern="[1-9][0-9]*" />} />)}
      <Button type="submit" label={t('filter')} intent="primary" busy={traffic.isFetching} />
    </form></Filters>
    <ReadState query={traffic} />
    <Choices label={t('traffic')} value={tab} onChange={setTab} options={[['hours', t('byHour')], ['minutes', t('drill')], ['visibility', t('visibility')]]} />
    {tab === 'hours' && data && <Hourly data={data} />}
    {tab === 'minutes' && <Suspense fallback={t('app:loading')}><Minutes key={origin} scope={query} /></Suspense>}
    {tab === 'visibility' && <Section title={t('visibility')}>
      <Command op="showFailures" label={t('save')} action="error_visibility" confirm={f => t('visibility') + ' · ' + t(f.get('show') === 'yes' ? 'yes' : 'no')}
        params={(f, header) => scalarParams('showFailures', { header, body: f.get('show') === 'yes' })}>
        <Field label={t('publicErrors')} control={<select className="control" name="show" defaultValue="" required>
          <option value="">—</option><option value="yes">{t('yes')}</option><option value="no">{t('no')}</option>
        </select>} />
      </Command>
      <p>{t('rebuildUnavailable')}</p>
    </Section>}
    {data && <>
      <Records focusId={typeof state?.focus === 'string' ? state.focus : undefined} caption={t('recentHint')} rows={data.calls} getRowId={c => c.call_id} pageSize={20} columns={[
        { header: t('timeline'), cell: ({ row }) => <Link data-focus-id={row.id} className="inline-flex min-h-touch items-center font-mono" state={{ origin, focus: row.id }}
          to={`/admin/calls/${encodeURIComponent(row.id)}`}>#{row.id}</Link> },
        { header: t('time'), cell: ({ row }) => <Clock value={row.original.created_at} /> },
        { header: t('user_id'), accessorKey: 'user_id' }, { header: t('model'), accessorKey: 'model' },
        { header: t('state'), accessorKey: 'state' }, { header: t('attempts'), accessorKey: 'attempts' },
        { header: t('charge'), accessorFn: c => c.amount == null ? '—' : c.amount + ' USD' },
      ]} />
      <Records caption={t('errors')} rows={data.errors} getRowId={e => e.call_id} pageSize={10} columns={[
        { header: t('time'), cell: ({ row }) => <Clock value={row.original.at} /> }, { header: t('timeline'), accessorKey: 'call_id' },
        { header: t('cause'), accessorKey: 'cause' }, { header: t('duration') + ' (ms)', accessorKey: 'duration_ms' },
        { header: t('action'), cell: ({ row }) => row.original.resolved ? t('resolved') : <Command op="acknowledgeAlert"
          action="resolve_error" label={t('resolve')} invalidate={['traffic']}
          params={(_, header) => ({ header, path: { id: row.id }, body: 'resolve_error' as const })} /> },
      ]} />
    </>}
  </>
}
