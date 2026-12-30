import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Choices, Clock, Details, ReadState, Records, Section, useResource } from './admin'

export default function Maintenance() {
  const { t } = useTranslation('ops')
  const [tab, setTab] = useState('policy')
  const policy = useResource('opsPolicy', {}, tab === 'policy')
  const log = useResource('logLevel', {}, tab === 'log')
  const tasks = useResource('cleanupTasks', {}, tab === 'cleanup')
  return <Section title={t('maintenance')}>
    <Choices label={t('maintenance')} value={tab} onChange={setTab} options={[['policy', t('policy')], ['log', t('log')], ['cleanup', t('cleanup')]]} />
    {tab === 'policy' && <>
      <ReadState query={policy} />
      {policy.data && <Details items={[
        [t('activeProbe'), t(policy.data.active ? 'yes' : 'no')], [t('passive'), t(policy.data.passive ? 'yes' : 'no')],
        [t('retention'), policy.data.retention_days], [t('slow'), policy.data.slow_ms],
        [t('hidden'), policy.data.hidden_models.join(', ') || '—'], [t('revision'), policy.data.revision],
      ]} />}
    </>}
    {tab === 'log' && <>
      <ReadState query={log} />
      {log.data && <Details items={[[t('log'), log.data.level], [t('seconds'), log.data.seconds]]} />}
    </>}
    {tab === 'cleanup' && <>
      <CleanupPreview />
      <ReadState query={tasks} />
      <Button label={t('refresh')} intent="secondary" className="justify-self-start" onClick={() => void tasks.refetch()} />
      {tasks.data && <Records caption={t('cleanup')} rows={tasks.data} getRowId={task => task.id} columns={[
        { header: 'ID', accessorKey: 'id' }, { header: t('time'), cell: ({ row }) => <Clock value={row.original.created_at} /> },
        { header: t('cutoff'), cell: ({ row }) => <Clock value={row.original.cutoff} /> },
        { header: t('state'), accessorKey: 'status' }, { header: t('removed'), accessorKey: 'removed' },
      ]} />}
    </>}
    <p className="text-sm text-muted-foreground">{t('blocked')}</p>
  </Section>
}

function CleanupPreview() {
  const { t } = useTranslation('ops')
  const [cutoff, setCutoff] = useState('')
  const preview = useResource('previewCleanup', { query: { cutoff } }, !!cutoff)
  // The exporter currently merges telemetry::Preview with the pricing schema.
  const data: unknown = preview.data
  return <>
    <form className="flex flex-wrap items-end gap-3" onChange={() => setCutoff('')} onSubmit={event => {
      event.preventDefault()
      setCutoff(new Date(String(new FormData(event.currentTarget).get('cutoff'))).toISOString())
    }}>
      <Field label={t('cutoff')} control={<Input name="cutoff" type="datetime-local" required />} />
      <Button type="submit" intent="secondary" label={t('preview')} />
    </form>
    {cutoff && <ReadState query={preview} />}
    {preview.isSuccess && (data && typeof data === 'object' && 'buckets' in data && typeof data.buckets === 'number'
      && 'probes' in data && typeof data.probes === 'number' && 'errors' in data && typeof data.errors === 'number'
      ? <Details items={[[t('buckets'), data.buckets], [t('probe'), data.probes], [t('failures'), data.errors]]} />
      : <p role="alert">{t('app:unavailable')}</p>)}
  </>
}
