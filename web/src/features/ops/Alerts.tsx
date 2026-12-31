import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import type { Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { ListDetail, Choices, Clock, Command, PageHeader, ReadState, Records, Section, useResource } from './admin'

const Reports = lazy(() => import('./Reports'))

export function AlertInbox() {
  const { t } = useTranslation('ops')
  const [tab, setTab] = useState('events')
  const [editing, setEditing] = useState('')
  const alerts = useResource('listAlerts', {}, tab !== 'reports')
  const rule = alerts.data?.rules.find(r => r.id === editing)
  return <>
    <PageHeader description={t('rules')} action={tab === 'rules' && <Button label={t('add')} intent="primary" onClick={() => setEditing('new')} />} />
    <Choices label={t('alerts')} value={tab} onChange={setTab}
      options={[['events', t('events')], ['rules', t('rulesTab')], ['reports', t('reports')]]} />
    {tab === 'reports' ? <Suspense fallback={t('app:loading')}><Reports /></Suspense> : <>
      <ReadState query={alerts} />
      {tab === 'events' && alerts.data && <Records caption={t('events')} rows={alerts.data.events} getRowId={e => e.id} pageSize={20} columns={[
        { header: t('time'), cell: ({ row }) => <Clock value={row.original.at} /> },
        { header: t('group_id'), accessorKey: 'group_id' }, { header: t('failures'), accessorKey: 'failures' },
        { header: t('rule'), cell: ({ row }) => <button type="button" className="min-h-row underline"
          onClick={() => { setEditing(row.original.rule_id); setTab('rules') }}>#{row.original.rule_id}</button> },
        { header: t('state'), cell: ({ row }) => row.original.resolved ? t('resolved') : <Command op="acknowledgeAlert"
          action="resolve_alert" label={t('resolve')} invalidate={['listAlerts']}
          params={(_, header) => ({ header, path: { id: row.id }, body: 'resolve_alert' as const })} /> },
      ]} />}
      {tab === 'rules' && alerts.data && <>
        <ListDetail title={t('rulesTab')} onClose={() => setEditing('')} list={<>
          <Records caption={t('rules')} rows={alerts.data.rules} getRowId={r => r.id ?? r.group_id} columns={[
            { header: t('group_id'), cell: ({ row }) => <button type="button" className="min-h-row underline" onClick={() => setEditing(row.id)}>{row.original.group_id}</button> },
            { header: t('threshold'), accessorKey: 'threshold' },
            { header: t('mute'), cell: ({ row }) => row.original.muted_until ? <Clock value={row.original.muted_until} /> : t('active') },
          ]} />
        </>}>
          {(editing === 'new' || rule) && <Rule key={editing + rule?.revision} rule={rule} close={() => setEditing('')} />}
        </ListDetail>
      </>}
    </>}
  </>
}

function Rule({ rule, close }: { rule: Schema['AlertRule'] | undefined; close: () => void }) {
  const { t, i18n } = useTranslation('ops')
  const { id, revision } = rule ?? {}
  return <Section title={rule ? t('rulesTab') + ' #' + id : t('add')}>
    <Command op="setAlert" label={t('save')} action="alert_rule" onDone={close} invalidate={['listAlerts']}
      params={(form, header) => {
        const mute = Number(form.get('mute'))
        return { header, body: {
          ...rule, group_id: rule?.group_id ?? String(form.get('group_id')), threshold: Number(form.get('threshold')),
          muted_until: mute === -1 ? rule?.muted_until ?? null : mute ? new Date(Date.now() + mute * 60000).toISOString() : null,
        } }
      }}>
      <div className="grid gap-3 sm:grid-cols-3">
        <Field label={t('group_id')} control={<Input name="group_id" required pattern="[1-9][0-9]*" defaultValue={rule?.group_id} readOnly={!!rule} />} />
        <Field label={t('threshold')} control={<Input name="threshold" type="number" required min={1} max={1000000} defaultValue={rule?.threshold ?? 5} />} />
        <Field label={t('mute')} control={<select className="control" name="mute">
          {rule?.muted_until && Date.parse(rule.muted_until) > Date.now() && <option value="-1">{formatInstant(rule.muted_until, i18n.language)}</option>}
          <option value="0">{t('active')}</option><option value="60">1 h</option><option value="1440">24 h</option>
        </select>} />
      </div>
    </Command>
    {id && revision && <Command op="removeAlertRule" label={t('delete')} action="remove_alert" danger invalidate={['listAlerts']}
      confirm={t('delete') + ' #' + id} params={(_, header) => ({ header: { ...header, 'If-Match': `"${revision}"` }, path: { id } })} onDone={close} />}
  </Section>
}
