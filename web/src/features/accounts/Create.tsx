import { useForm } from '@tanstack/react-form'
import { useTranslation } from 'react-i18next'
import { Command, ReadState, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export default function CreateAccount({ done }: { done: (id: string) => void }) {
  const { t } = useTranslation('accounts')
  const groups = useResource('listGroups', {})
  const form = useForm({ defaultValues: { platform: '', access: '' } })
  const rows = groups.data?.items ?? []
  const platforms = new Set(rows.flatMap(g => [g.platform, ...Object.values(g.adapters ?? {})]))
  return <>
    <ReadState query={groups} />
    {groups.data && !rows.length && <p>{t('needGroup')}</p>}
    {!!rows.length && <Command op="createAccount" label={t('create')} action="create_account" invalidate={['listAccounts']}
      params={(data, header) => ({ header, body: {
        name: String(data.get('name')).trim(), enabled: data.has('enabled'),
        capacity: Number(data.get('capacity')), cost_multiplier: String(data.get('cost_multiplier')),
        platform: form.state.values.platform, access_mode: form.state.values.access, group_ids: data.getAll('group_ids').map(String),
      } })} onDone={value => done(value.id)}>
      <form.Field name="platform">{field => <Field label={t('platform')} control={<select className="control" required
        value={field.state.value} onChange={e => { field.handleChange(e.target.value); form.setFieldValue('access', '') }}>
        <option value="">{t('choose')}</option>{[...platforms].map(name => <option key={name}>{name}</option>)}
      </select>} />}</form.Field>
      <form.Subscribe selector={state => state.values}>{({ platform, access }) => platform && <>
        <form.Field name="access">{field => <Field label={t('access')} control={<select required className="control"
          value={field.state.value} onChange={e => field.handleChange(e.target.value)}>
          <option value="">{t('choose')}</option>
          {(platform === 'simulated' || platform === 'compatible' ? ['local'] : ['oauth', 'direct']).map(mode => <option key={mode}>{mode}</option>)}
        </select>} />}</form.Field>
        {access && <div key={platform} className="grid gap-3">
          <Field label={t('group')} hint={t('multiple')} control={<select required multiple className="control" name="group_ids">
            {rows.filter(g => g.platform === platform || Object.values(g.adapters ?? {}).includes(platform))
              .map(g => <option value={g.id} key={g.id}>{g.name}</option>)}
          </select>} />
          <Field label={t('name')} control={<Input name="name" required pattern=".*\S.*" />} />
          <Field label={t('cost')} control={<Input name="cost_multiplier" type="number" required defaultValue="1" min="0" max="1" step="any" />} />
          <Field label={t('capacity')} control={<Input name="capacity" type="number" min="1" required defaultValue={1} />} />
          <label className="flex min-h-touch items-center gap-2"><input type="checkbox" name="enabled" defaultChecked />{t('active')}</label>
        </div>}
      </>}</form.Subscribe>
    </Command>}
  </>
}
