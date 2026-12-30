import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { ActionForm, Input, intent } from './shared'
import { Field } from '../../shared/ui/Field'
import { Finance } from './Finance'
import { Inspection } from './Inspection'
import { Accounts } from './Accounts'
import { Pricing } from './Pricing'

export function Administration({ user }: { user: Schema['Me'] }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const [selected, select] = useState('')
  const groups = useQuery({
    queryKey: ['groups', user.id],
    queryFn: ({ signal }) => api('listGroups', {}, signal),
  })
  const current = groups.data?.items.find(g => g.id === selected) ?? groups.data?.items[0]
  return (
    <section className="panel grid gap-5">
      <h2 className="text-lg font-semibold">{t('configure')}</h2>
      <ActionForm label={t('create')} submit={async data => {
        const row = await api('createGroup', { header: intent(), body: {
          platform: String(data.get('platform')), name: String(data.get('name')), member_ids: [String(data.get('member'))], models: [String(data.get('model'))], mixed: false,
        } })
        select(row.id)
        await Promise.all([groups.refetch(), cache.invalidateQueries({ queryKey: ['session'] })])
      }}>
        <Input name="name" />
        <Field label={t('platform')} control={
          <select className="control" name="platform">
            <option value="simulated">{t('simulated')}</option>
            <option value="compatible">{t('compatible')}</option>
          </select>
        } />
        <Input name="member" initial={user.id} numeric />
        <Input name="model" initial="local" />
      </ActionForm>
      {groups.isError && <p role="alert">{t('failed')}</p>}
      {current && (
        <>
          <Field label={t('groups')} control={
            <select className="control" value={current.id} onChange={e => select(e.target.value)}>
              {groups.data?.items.map(g => <option key={g.id} value={g.id}>{g.name} · #{g.id} · {t(g.platform)}</option>)}
            </select>
          } />
          <div className="grid gap-6 lg:grid-cols-2" key={current.id}>
            <Accounts owner={user.id} group={current} />
            {current.models.map(model => <Pricing key={model} group={current.id} model={model} />)}
          </div>
        </>
      )}
      <Inspection editable />
      {current && <Finance group={current.id} owner={user.id} />}
    </section>
  )
}
