import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useRead } from '../../api/useRead'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'
import { PriceEditor, PricePreview } from './PriceEditor'

export function Pricing() {
  const { t } = useTranslation('pricing')
  const groups = useRead('listGroups', {})
  const [selected, setSelected] = useState('')
  const group = groups.data?.items.find(g => g.id === selected) ?? groups.data?.items[0]
  const [alias, setAlias] = useState('')
  const model = group?.models.find(m => m === alias) ?? group?.models[0]
  const [operation, setOperation] = useState('chat')
  return <section className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <RequestStatus state={groups} />
    {groups.isSuccess && !group && <p>{t('empty', { ns: 'app' })}</p>}
    {group && <div className="panel grid min-w-0 gap-3 sm:grid-cols-3">
      <Field label={t('group')} control={
        <select className="control" value={group.id} onChange={e => setSelected(e.target.value)}>
          {groups.data?.items.map(g => <option key={g.id} value={g.id}>{g.name} · {g.platform}</option>)}
        </select>
      } />
      <Field label={t('model')} control={
        <select className="control" value={model ?? ''} onChange={e => setAlias(e.target.value)}>
          {group.models.map(m => <option key={m}>{m}</option>)}
        </select>
      } />
      <Field label={t('operation')} control={
        <select className="control" value={operation} onChange={e => setOperation(e.target.value)}>
          {['chat','responses','messages','embeddings','generateContent','images'].map(op => <option key={op}>{op}</option>)}
        </select>
      } />
    </div>}
    {group && model && <div className="grid min-w-0 items-start gap-4 md:grid-cols-2" key={JSON.stringify([group.id, model, operation])}>
      <PriceEditor group={group.id} model={model} operation={operation} />
      <PricePreview group={group.id} model={model} operation={operation} />
    </div>}
  </section>
}
