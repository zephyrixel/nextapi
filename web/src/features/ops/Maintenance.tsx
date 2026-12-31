import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Choices, Clock, Command, Details, ReadState, Records, Section, useMember, useResource } from './admin'

export default function Maintenance() {
  const { t } = useTranslation('ops')
  const { admin } = useMember()
  const [tab, setTab] = useState('policy')
  const [level, setLevel] = useState('')
  const policy = useResource('opsPolicy', {}, tab === 'policy')
  const log = useResource('logLevel', {}, tab === 'log')
  const tasks = useResource('cleanupTasks', {}, tab === 'cleanup')
  return <Section title={t('maintenance')}>
    <Choices label={t('maintenance')} value={tab} onChange={setTab} options={[
      ['policy', t('policy')], ['log', t('log')], ['cleanup', t('cleanup')],
      ...admin ? [['backup', t('backup')] as const] : [],
    ]} />
    {admin && tab === 'backup' && <Backup />}
    {tab === 'policy' && <>
      <ReadState query={policy} />
      {policy.data && <Policy key={policy.data.revision} policy={policy.data} />}
    </>}
    {tab === 'log' && <>
      <ReadState query={log} />
      {log.data && <>
        <Details items={[[t('log'), log.data.level], [t('seconds'), log.data.seconds]]} />
        <Command op="setLogLevel" action="operations" label={t('saveLog')} invalidate={['logLevel']}
          confirm={f => f.get('level') ? [f.get('level'), f.get('seconds'), t('logDuration')].join(' · ') : t('resetLog')}
          params={(f, header) => ({ header, body: { level: String(f.get('level')) || null, seconds: Number(f.get('seconds')) } })}>
          <Field label={t('log')} control={<select name="level" className="control" value={level} onChange={event => setLevel(event.target.value)}>
            <option value="">{t('resetLog')}</option>
            {['error', 'warn', 'info', 'debug'].map(level => <option key={level}>{level}</option>)}
          </select>} />
          {level && <Field label={t('logDuration')} control={<Input type="number" name="seconds" min={30} max={3600} defaultValue={300} required />} />}
        </Command>
      </>}
    </>}
    {tab === 'cleanup' && <>
      <CleanupPreview />
      <ReadState query={tasks} />
      <Button label={t('refresh')} intent="secondary" className="justify-self-start" onClick={() => void tasks.refetch()} />
      {tasks.data && <Records caption={t('cleanup')} rows={tasks.data} getRowId={task => task.id} columns={[
        { header: 'ID', accessorKey: 'id' }, { header: t('time'), cell: ({ row }) => <Clock value={row.original.created_at} /> },
        { header: t('cutoff'), cell: ({ row }) => <Clock value={row.original.cutoff} /> },
        { header: t('state'), accessorKey: 'status' }, { header: t('removed'), accessorKey: 'removed' },
        { header: t('action'), cell: ({ row }) => ['pending', 'running'].includes(row.original.status) &&
          <Command op="cancelCleanup" label={t('cancelCleanup')} action="operations" invalidate={['cleanupTasks']}
            confirm={t('cancelCleanup') + ' #' + row.id} params={(_, header) => ({ header, path: { id: row.id } })} /> },
      ]} />}
    </>}
  </Section>
}

function Policy({ policy }: { policy: Schema['OpsPolicy'] }) {
  const { t } = useTranslation('ops')
  return <Command op="saveOpsPolicy" action="operations" label={t('save')} invalidate={['opsPolicy']}
    confirm={f => t('savePolicyConfirm', { days: f.get('retention_days') })}
    params={(f, header) => ({ header, body: {
      revision: policy.revision, active: f.has('active'), passive: f.has('passive'),
      retention_days: Number(f.get('retention_days')), slow_ms: Number(f.get('slow_ms')),
      hidden_models: String(f.get('hidden_models')).split('\n').map(s => s.trim()).filter(Boolean),
    } })}>
    <p>{t('revision')} · {policy.revision}</p>
    <label><input name="active" type="checkbox" defaultChecked={policy.active} /> {t('activeProbe')}</label>
    <label><input name="passive" type="checkbox" defaultChecked={policy.passive} /> {t('passive')}</label>
    <div className="grid gap-3 sm:grid-cols-2">
      <Field label={t('retention')} control={<Input name="retention_days" type="number" required min={30} max={365} defaultValue={policy.retention_days} />} />
      <Field label={t('slow')} control={<Input name="slow_ms" type="number" required min={50} max={600000} defaultValue={policy.slow_ms} />} />
    </div>
    <Field label={t('hidden')} hint={t('onePerLine')} control={<textarea name="hidden_models" className="control" rows={3} defaultValue={policy.hidden_models.join('\n')} />} />
  </Command>
}

function CleanupPreview() {
  const { t } = useTranslation('ops')
  const [cutoff, setCutoff] = useState('')
  const preview = useResource('previewCleanup', { query: { cutoff } }, !!cutoff)
  const data = preview.data
  return <>
    <form className="flex flex-wrap items-end gap-3" onChange={() => setCutoff('')} onSubmit={event => {
      event.preventDefault()
      setCutoff(new Date(String(new FormData(event.currentTarget).get('cutoff'))).toISOString())
    }}>
      <Field label={t('cutoff')} control={<Input name="cutoff" type="datetime-local" required />} />
      <Button type="submit" intent="secondary" label={t('preview')} />
    </form>
    {cutoff && <ReadState query={preview} />}
    {cutoff && data && <>
      <Details items={[[t('buckets'), data.buckets], [t('probe'), data.probes], [t('failures'), data.errors]]} />
      <Command key={cutoff} op="cleanupUsage" action="operations" danger label={t('startCleanup')}
        confirm={t('cleanupConfirm', { cutoff })} invalidate={['cleanupTasks', 'previewCleanup']}
        params={(_, header) => ({ header, body: { cutoff } })} />
    </>}
  </>
}

function Backup() {
  const { t } = useTranslation('ops')
  const status = useResource('backupStatus', {})
  const data = status.data
  return <>
    <ReadState query={status} />
    <Button label={t('refresh')} intent="secondary" className="justify-self-start" busy={status.isFetching}
      onClick={() => void status.refetch()} />
    {data && <>
      <Details items={[
        [t('backupAgent'), t(data.online ? 'backupOnline' : 'backupOffline')],
        [t('backupChecked'), <Clock value={data.checked_at} />],
        [t('backupTask'), data.request_id ?? '—'],
        [t('backupState'), t('backupPhase.' + data.phase)],
        [t('backupRequested'), <Clock value={data.requested_at} />],
        [t('backupFinished'), <Clock value={data.finished_at} />],
      ]} />
      <p className="text-sm text-muted-foreground">{t('backupHint')}</p>
      <Command op="requestBackup" action="backup" label={t('backupRequest')} invalidate={['backupStatus']}
        disabled={!data.online || ['queued', 'running'].includes(data.phase)} repeatable
        confirm={t('backupConfirm')} successLabel={t('backupAccepted')}
        params={(_, header) => ({ header, body: {} })} />
    </>}
  </>
}
