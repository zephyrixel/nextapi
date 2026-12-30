import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '@/api/http'
import { Choices, Clock, Command, Details, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'

export default function Moderation() {
  const { t } = useTranslation(['settings','ops'])
  const groups = useResource('listGroups', {})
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
          {policy ? <Details items={[
            [t('mode'), policy.mode], [t('detector'), policy.detector], [t('model'), policy.model],
            [t('threshold'), policy.threshold], [t('keywords'), policy.keyword_count], [t('sampleRate'), policy.sample_bps],
            [t('days'), policy.retention_days], [t('strikes'), policy.strikes], [t('ban'), policy.ban_minutes],
            [t('images'), t(policy.scan_images ? 'on' : 'off')], [t('notify'), t(policy.notify ? 'on' : 'off')],
            [t('revision'), policy.revision],
          ]} /> : <p>{t('app:empty')}</p>}
          <Experiments key={id} group={id} data={status.data} />
        </>}
      </> : <Events key={id} group={id} />}
      <p className="text-sm text-muted-foreground">{t('ops:blocked')}</p>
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
    {events.data && <Records caption={t('eventsHint')} rows={events.data} getRowId={event => event.id} pageSize={20} columns={[
      { header: t('time'), cell: ({ row }) => <Clock value={row.original.created_at} /> },
      { header: t('user'), accessorKey: 'user_id' }, { header: t('call'), accessorKey: 'call_id' },
      { header: t('kind'), accessorKey: 'kind' }, { header: t('outcome'), accessorKey: 'outcome' },
      { header: t('score'), accessorFn: event => event.score ?? '—' }, { header: t('reversed'), accessorFn: event => t(event.reversed ? 'on' : 'off') },
    ]} />}
  </>
}
