import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'
import { Choices, PageHeader, ReadState, Section, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import Monitor from './Monitor'
import { Templates } from './Templates'

export function HealthWorkspace() {
  const { t } = useTranslation('accounts')
  const [params, setParams] = useSearchParams()
  const [tool, setTool] = useState('monitor')
  const accounts = useResource('listAccounts', {})
  const current = accounts.data?.items.find(a => a.id === params.get('account'))
  return <>
    <PageHeader description={t('healthHint')} />
    <ReadState query={accounts} />
    {accounts.data && <Field label={t('name')} control={<select className="control max-w-lg" value={current?.id ?? ''}
      onChange={event => setParams(event.target.value ? { account: event.target.value } : {})}>
      <option value="">{t('choose')}</option>
      {accounts.data.items.map(a => <option key={a.id} value={a.id}>{a.name} · {a.platform}</option>)}
    </select>} />}
    {current && <>
      <Choices label={current.name} value={tool} onChange={setTool} options={[['monitor', t('policy')], ['templates', t('templates')]]} />
      <Section title={current.name} key={current.id}>
        {tool === 'monitor' ? <Monitor id={current.id} /> : <Templates id={current.id} />}
      </Section>
    </>}
  </>
}
