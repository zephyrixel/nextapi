import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Command, Details, ReadState, Records, useResource } from '@/features/ops/admin'

export function Templates({ id }: { id: string }) {
  const { t } = useTranslation(['accounts', 'ops'])
  const templates = useResource('probeTemplates', {})
  const [templateId, setTemplateId] = useState('')
  const selected = templates.data?.find(row => row.id === templateId)
  const impact = useResource('probeImpact', { query: { accounts: id } })
  const target = impact.data?.find(row => row.id === id && row.eligible)
  return <>
    <ReadState query={templates} /><ReadState query={impact} />
    {templates.data && <Field label={t('templateName')} control={<select className="control max-w-lg" value={templateId} onChange={e => setTemplateId(e.target.value)}>
      <option value="">{t('newTemplate')}</option>
      {templates.data.map(template => <option value={template.id} key={template.id}>{template.name}</option>)}
    </select>} />}
    {impact.data?.map(effect => <Details key={effect.id} items={[
      [t('eligible'), t(effect.eligible ? 'yes' : 'no')], [t('interval'), selected && effect.eligible ? (effect.seconds ?? '—') + ' → ' + selected.seconds : effect.seconds], [t('revision'), effect.revision],
    ]} />)}
    {templates.data && <Records rows={templates.data} caption={t('templates')} getRowId={row => row.id} columns={[
      { header: t('templateName'), accessorKey: 'name' }, { header: t('interval'), accessorKey: 'seconds' },
      { header: t('references'), accessorFn: row => row.references.join(', ') || '—' },
    ]} />}
    {templates.data && <div key={selected?.id + '/' + selected?.revision} className="grid gap-3">
      <Command op="saveProbeTemplate" action="probe_template" label={t(selected ? 'save' : 'newTemplate')}
        invalidate={['probeTemplates']} onDone={setTemplateId} params={(form, header) => ({ header, body: {
          ...selected && { id: selected.id, revision: selected.revision },
          name: String(form.get('name')).trim(), seconds: Number(form.get('seconds')), remove: false,
        } })}>
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label={t('templateName')} control={<Input name="name" maxLength={64} defaultValue={selected?.name} required />} />
          <Field label={t('interval')} control={<Input name="seconds" type="number" min={60} max={600} defaultValue={selected?.seconds ?? 300} required />} />
        </div>
      </Command>
      {selected && <div className="flex flex-wrap gap-3">
        {target && <Command op="applyProbeTemplate" action="apply_probe_template" label={t('applyTemplate')}
          invalidate={['probeTemplates', 'probeImpact', 'listAccounts']} confirm={t('confirmTemplate', { name: selected.name, id, seconds: selected.seconds })}
          params={(_, header) => ({ header, body: { template_id: selected.id, revision: selected.revision,
            targets: [{ id, revision: target.revision }] } })} />}
        {!selected.references.length && <Command op="saveProbeTemplate" action="probe_template" danger label={t('remove')}
          invalidate={['probeTemplates']} confirm={t('remove') + ' · ' + selected.name} onDone={() => setTemplateId('')}
          params={(_, header) => ({ header, body: { id: selected.id, revision: selected.revision, seconds: selected.seconds, remove: true } })} />}
      </div>}
    </div>}
  </>
}
