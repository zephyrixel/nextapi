import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Field } from '@/shared/ui/Field'
import { Details, ReadState, Records, useResource } from '@/features/ops/admin'

export function Templates({ id }: { id: string }) {
  const { t } = useTranslation(['accounts', 'ops'])
  const templates = useResource('probeTemplates', {})
  const [templateId, setTemplateId] = useState('')
  const selected = templates.data?.find(row => row.id === templateId)
  const impact = useResource('probeImpact', { query: { accounts: id } })
  return <>
    <ReadState query={templates} /><ReadState query={impact} />
    {templates.data && <Field label={t('templateName')} control={<select className="control max-w-lg" value={templateId} onChange={e => setTemplateId(e.target.value)}>
      <option value="">{t('choose')}</option>
      {templates.data.map(template => <option value={template.id} key={template.id}>{template.name}</option>)}
    </select>} />}
    {impact.data?.map(effect => <Details key={effect.id} items={[
      [t('eligible'), t(effect.eligible ? 'yes' : 'no')], [t('interval'), selected && effect.eligible ? (effect.seconds ?? '—') + ' → ' + selected.seconds : effect.seconds], [t('revision'), effect.revision],
    ]} />)}
    {templates.data && <Records rows={templates.data} caption={t('templates')} getRowId={row => row.id} columns={[
      { header: t('templateName'), accessorKey: 'name' }, { header: t('interval'), accessorKey: 'seconds' },
      { header: t('references'), accessorFn: row => row.references.join(', ') || '—' },
    ]} />}
    <p className="text-sm text-muted-foreground">{t('ops:blocked')}</p>
  </>
}
