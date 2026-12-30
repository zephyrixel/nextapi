import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Choices, PageHeader, ReadState, Section, useResource } from '@/features/ops/admin'
import { Preview, TargetFields } from '@/features/routing/simulation'
import { Field } from '@/shared/ui/Field'
import { PriceEditor } from './PriceEditor'

const Tariff = lazy(() => import('./Tariff'))

export function Pricing() {
  const { t } = useTranslation('pricing')
  const groups = useResource('listGroups', {})
  const [selected, setSelected] = useState('')
  const group = groups.data?.items.find(g => g.id === selected) ?? groups.data?.items[0]
  const [alias, setAlias] = useState('')
  const model = group?.models.find(m => m === alias) ?? group?.models[0]
  const [operation, setOperation] = useState('chat')
  const [tab, setTab] = useState('price')
  const [version, setVersion] = useState(0)
  return <>
    <PageHeader description={t('policy')} />
    <ReadState query={groups} />
    {groups.data && !group && <Link to="/admin/groups">{t('needGroup')}</Link>}
    {group && <>
      <Choices label={t('title')} value={tab} onChange={setTab} options={[['price', t('new')], ['time', t('tariff')]]} />
      <div className="grid min-w-0 items-end gap-3 md:grid-cols-3">
        <Field label={t('group')} control={<select className="control" value={group.id} onChange={e => { setSelected(e.target.value); setAlias('') }}>
          {groups.data?.items.map(g => <option key={g.id} value={g.id}>{g.name} · {g.platform}</option>)}
        </select>} />
        {tab === 'price' && model && <TargetFields models={group.models} model={model} operation={operation} setModel={setAlias} setOperation={setOperation} />}
      </div>
      {tab === 'time' ? <Suspense fallback={t('app:loading')}><Tariff id={group.id} /></Suspense> : model &&
        <div className="grid min-w-0 items-start gap-4 lg:grid-cols-2" key={JSON.stringify([group.id, model, operation])}>
          <Section title={t('new')}>
            <PriceEditor group={group} model={model} operation={operation} invalidate={() => setVersion(v => v + 1)} />
          </Section>
          <Section title={t('preview')}>
            <p className="text-sm text-muted-foreground">{t('hint')}</p>
            <Preview revision={version} op="previewPrice" group={group.id} model={model} operation={operation} />
          </Section>
        </div>}
    </>}
  </>
}
