import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Params } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Command, ReadState, Records, Section, useMember, useResource } from './admin'

type Range = Params<'trafficMinutes'>['query']

export default function Minutes({ scope }: { scope: NonNullable<Params<'traffic'>['query']> }) {
  const { t } = useTranslation('ops')
  const [selection, setSelection] = useState<Range>()
  const [invalid, setInvalid] = useState(false)
  return <Section title={t('drill')}>
    <form className="grid items-end gap-3 sm:grid-cols-2 lg:grid-cols-3" onChange={() => { setSelection(undefined); setInvalid(false) }} onSubmit={e => {
      e.preventDefault()
      const data = new FormData(e.currentTarget)
      const value = (key: string) => String(data.get(key))
      const from = Date.parse(value('from'))
      const to = Date.parse(value('to'))
      if (to <= from || to - from > 31 * 86400000) { setInvalid(true); return }
      setSelection({ from: new Date(from).toISOString(), to: new Date(to).toISOString(), source: value('source'),
        interval: value('interval'), dimension: value('dimension'), ...scope.group_id && { group_id: scope.group_id },
        ...scope.user_id && { users: scope.user_id }, ...scope.grant_id && { grants: scope.grant_id } })
    }}>
      {['from','to'].map(key => <Field key={key} label={t(key)} control={<Input name={key} type="datetime-local" required />} />)}
      <Field label={t('source')} control={<select name="source" className="control">
        <option value="passive">{t('passive')}</option><option value="active">{t('activeProbe')}</option>
      </select>} />
      <Field label={t('dimension')} control={<select className="control" name="dimension">
        {['summary','model','user','grant','account','group','latency','error','matrix'].map(k => <option key={k} value={k}>{t('dim_' + k)}</option>)}
      </select>} />
      <Field label={t('interval')} control={<select className="control" name="interval">
        {['minute','hour','day','total'].map(k => <option key={k} value={k}>{t(k)}</option>)}
      </select>} />
      <Button type="submit" label={t('filter')} intent="secondary" />
    </form>
    <p className="text-sm text-muted-foreground" role={invalid ? 'alert' : undefined}>{t('rangeHint')}</p>
    {selection && <Results query={selection} />}
  </Section>
}

function Results({ query }: { query: Range }) {
  const { t } = useTranslation('ops')
  const { can } = useMember()
  const { from, to } = query
  const canRebuild = Date.parse(to) <= Date.now() && Date.parse(to) - Date.parse(from) <= 86400000
  const minutes = useResource('trafficMinutes', { query })
  return <>
    <ReadState query={minutes} />
    {minutes.data && <>
      {can('analytics') && <>
        <p className="text-sm text-muted-foreground">{t('rebuildHint')}</p>
        <Command key={from + to} op="rebuildMinutes" action="analytics" label={t('rebuild')} disabled={!canRebuild}
          confirm={t('rebuildHint') + ' · ' + from + ' – ' + to} invalidate={['trafficMinutes']}
          params={(_, header) => ({ header, body: { from, to } })} />
      </>}
      {minutes.data.length >= 1000 && <p role="status" className="text-warning">{t('rowLimit')}</p>}
      <Records rows={minutes.data} caption={[t(query.source === 'active' ? 'activeProbe' : 'passive'), t(query.interval), t('dim_' + query.dimension)].join(' · ')}
        getRowId={r => r.bucket + '/' + r.dimension} pageSize={25} columns={[
          { header: 'UTC', accessorFn: r => r.bucket || '—' }, { header: t('dimension'), accessorKey: 'dimension' },
          { header: t('requestCount'), accessorKey: 'requests' }, { header: t('failures'), accessorKey: 'errors' },
          { header: t('units'), accessorKey: 'units' }, { header: t('charge'), accessorKey: 'billed' },
          { header: t('maxMs'), accessorKey: 'max_ms' },
        ]} />
    </>}
  </>
}
