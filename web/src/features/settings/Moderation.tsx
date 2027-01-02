import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '@/api/http'
import { Choices, Clock, Command, ReadState, Records, Section, useMember, useResource, useCollection } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { GuardEditor } from './GuardEditor'
import { RequestStatus } from '@/shared/ui/RequestStatus'

export default function Moderation() {
  const { t } = useTranslation(['settings','ops'])
  const groups = useCollection('listGroups')
  const [id, setId] = useState('')
  const [tab, setTab] = useState('policy')
  const status = useResource('moderationStatus', { path: { id } }, !!id && tab === 'policy')
  const policy = status.data?.policy
  return <Section title={t('moderation')}>
    <ReadState query={groups} />
    {groups.data && <Field label={t('group')} control={<select value={id} className="control max-w-lg" onChange={e => setId(e.target.value)}>
      <option value="">—</option>
      {groups.data.items.map(g => <option value={g.id} key={g.id}>{g.name} · {g.platform}</option>)}
    </select>} />}
    {id && groups.data && <>
      <Choices value={tab} onChange={setTab} label={t('moderation')} options={[['policy', t('policy')], ['events', t('events')]]} />
      {tab === 'policy' ? <>
        <ReadState query={status} />
        {status.data && <>
          <GuardEditor key={id + '/' + policy?.revision} group={id} data={status.data} />
          <Experiments key={id} group={id} data={status.data} />
        </>}
      </> : <Events key={id} group={id} />}
    </>}
  </Section>
}

function Experiments({ data, group }: { data: Schema['GuardStatus']; group: string }) {
  const { t } = useTranslation('settings')
  const [score, setScore] = useState<number>()
  const [name, setName] = useState(data.scanners[0]?.name ?? '')
  const scanner = data.scanners.find(item => item.name === name)
  const preview = useMutation({ gcTime: 0, mutationFn: (sample: string) => api('previewKeywords', { body: { group_id: group, sample } }) })
  return <div className="grid min-w-0 items-start gap-4 lg:grid-cols-2">
    {data.policy && <form className="grid gap-3" onChange={() => preview.reset()} onSubmit={e => {
      e.preventDefault()
      preview.mutate(String(new FormData(e.currentTarget).get('sample')))
    }}>
      <Field label={t('sample')} control={<textarea className="control" rows={4} name="sample" maxLength={16384} required />} />
      <Button type="submit" intent="secondary" label={t('keywordPreview')} busy={preview.isPending} />
      <RequestStatus state={preview} />
      {preview.data && <p role="status">{t('matches')} · {preview.data.join(', ') || '—'}</p>}
    </form>}
    {scanner && <Command op="testDetector" onDone={result => { if (typeof result === 'number') setScore(result) }}
      onEdit={() => setScore(undefined)} repeatable successLabel={t('testOk')} label={t('testDetector')} params={form => ({ body: { name, model: String(form.get('model')) } })}>
      <Field label={t('detector')} control={<select className="control" value={name} onChange={e => setName(e.target.value)}>
        {data.scanners.map(s => <option key={s.name} value={s.name}>{s.name} · {s.engine}</option>)}
      </select>} />
      <Field label={t('model')} control={<select key={name} className="control" required name="model">
        {scanner.models.map(m => <option key={m}>{m}</option>)}
      </select>} />
    </Command>}
    {score != null && <p role="status">{t('score')} · {score}</p>}
  </div>
}

function Events({ group }: { group: string }) {
  const { t } = useTranslation('settings')
  const events = useMutation({ gcTime: 0, mutationFn: (body: Schema['EventFilter']) => api('moderationEvents', { body }) })
  return <>
    <form className="grid items-end gap-3 sm:grid-cols-3" onChange={() => events.reset()} onSubmit={e => {
      e.preventDefault()
      const form = new FormData(e.currentTarget)
      const before = String(form.get('before'))
      events.mutate({ group_id: group, ids: [], user_id: String(form.get('user_id')) || null, before: before ? new Date(before).toISOString() : null })
    }}>
      <Field label={t('user')} control={<Input name="user_id" inputMode="numeric" pattern="[1-9][0-9]*" />} />
      <Field label={t('before')} control={<Input name="before" type="datetime-local" />} />
      <Button type="submit" intent="secondary" label={t('query')} busy={events.isPending} />
    </form>
    <RequestStatus state={events} />
    {events.data && <Review group={group} rows={events.data} reload={() => {
      if (events.variables) events.mutate(events.variables)
    }} />}
  </>
}

function Review({ group, rows, reload }: { group: string; rows: Schema['ModerationEvent'][]; reload: () => void }) {
  const { t } = useTranslation('settings')
  const { can } = useMember()
  const [selected, setSelected] = useState<ReadonlyMap<string, string>>(new Map())
  const [action, setAction] = useState('')
  const targets = rows.filter(event => selected.has(event.id))
  const actions = [
    ...targets.every(e => e.outcome === 'blocked' && !e.reversed) ? ['reverse'] : [],
    'unblock', ...targets.every(e => e.session) ? ['exempt'] : [], ...can('purge_events') ? ['purge'] : [],
  ]
  return <>
    <Records caption={t('eventsHint')} rows={rows} getRowId={event => event.id} pageSize={20}
      selection={{ kind: 'explicit', revisions: selected }} getRowLabel={e => e.kind} revision={e => e.revision}
      onSelect={next => { setSelected(next); setAction('') }} columns={[
      { header: t('time'), cell: ({ row }) => <Clock value={row.original.created_at} /> },
      { header: t('user'), accessorKey: 'user_id' }, { header: t('call'), accessorKey: 'call_id' },
      { header: t('kind'), accessorKey: 'kind' }, { header: t('outcome'), accessorKey: 'outcome' },
      { header: t('score'), accessorFn: event => event.score ?? '—' }, { header: t('reversed'), accessorFn: event => t(event.reversed ? 'on' : 'off') },
    ]} />
    {selected.size > 0 && <Command key={[...selected.keys()].join()} op="reviewModeration" action="moderation"
      label={t('reviewEvents', { count: selected.size })} danger={action === 'purge'}
      confirm={f => [t('review_' + action), '#' + [...selected.keys()].join(', #'), f.get('reason')].join(' · ')}
      onDone={reload} onConflict={reload}
      params={(f, header) => ({ header, body: { group_id: group, action, events: [...selected.keys()],
        reason: String(f.get('reason')), minutes: action === 'exempt' ? Number(f.get('minutes')) : null } })}>
      <Field label={t('action')} control={<select className="control" required value={action} onChange={e => setAction(e.target.value)}>
        <option value="">—</option>
        {actions.map(k => <option value={k} key={k}>{t('review_' + k)}</option>)}
      </select>} />
      {action === 'exempt' && <Field label={t('exemptMinutes')} control={<Input name="minutes" type="number" required min={1} max={1440} />} />}
      <Field label={t('reasonCode')} hint={t('reasonHint')} control={<Input name="reason" required pattern="[a-z_]+" maxLength={128} />} />
    </Command>}
  </>
}
