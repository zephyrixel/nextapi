import { useTranslation } from 'react-i18next'
import { Command, ReadState, useCollection } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { useAccountFields } from './useAccountFields'

export default function CreateAccount({ done }: { done: (id: string) => void }) {
  const { t } = useTranslation('accounts')
  const groups = useCollection('listGroups')
  const { platform, access, set } = useAccountFields()
  const rows = groups.data?.items ?? []
  const platforms = new Set(rows.flatMap(g => [g.platform, ...Object.values(g.adapters ?? {})]))
  return <>
    <ReadState query={groups} />
    {groups.data && !rows.length && <p>{t('needGroup')}</p>}
    {!!rows.length && <Command op="createAccount" label={t('create')} action="create_account" invalidate={['listAccounts']}
      params={(data, header) => ({ header, body: {
        name: String(data.get('name')).trim(), enabled: data.has('enabled'),
        capacity: Number(data.get('capacity')), cost_multiplier: String(data.get('cost_multiplier')),
        platform, access_mode: access, group_ids: data.getAll('group_ids').map(String),
      } })} onDone={value => done(value.id)}>
      <Field label={t('platform')} control={<select className="control" required
        value={platform} onChange={e => { set('platform', e.target.value); set('access', '') }}>
        <option value="">{t('choose')}</option>{[...platforms].map(name => <option key={name}>{name}</option>)}
      </select>} />
      {platform && <>
        <Field label={t('access')} control={<select required className="control"
          value={access} onChange={e => set('access', e.target.value)}>
          <option value="">{t('choose')}</option>
          {(platform === 'simulated' || platform === 'compatible' ? ['local'] : ['oauth', 'direct']).map(mode => <option key={mode}>{mode}</option>)}
        </select>} />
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
      </>}
    </Command>}
  </>
}
