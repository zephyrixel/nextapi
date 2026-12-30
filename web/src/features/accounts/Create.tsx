import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import { api } from '../../api/http'
import { useRead } from '../../api/useRead'
import { CommandForm } from '../../shared/ui/CommandForm'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function CreateAccount() {
  const { t } = useTranslation('accounts')
  const cache = useQueryClient()
  const groups = useRead('listGroups', {})
  return <details className="panel min-w-0">
    <summary className="cursor-pointer font-semibold">{t('create')}</summary>
    <RequestStatus state={groups} />
    {groups.data?.items.length === 0 && <p>{t('needGroup')}</p>}
    {!!groups.data?.items.length && <CommandForm label={t('create')} submit={async (data, header) => {
      const group = groups.data.items.find(g => g.id === data.get('group'))
      if (!group) throw new Error('group')
      await api('createAccount', { header, body: {
        group_ids: [group.id], platform: group.platform, access_mode: 'oauth',
        name: String(data.get('name')), cost_multiplier: String(data.get('cost')),
        capacity: Number(data.get('capacity')), enabled: true,
      } })
      await cache.invalidateQueries({ queryKey: ['accounts'] })
    }}>
      <Field label={t('group')} control={<select className="control" name="group" required>
        {groups.data.items.map(g => <option value={g.id} key={g.id}>{g.name} · {g.platform}</option>)}
      </select>} />
      <Field label={t('name')} control={<input className="control" name="name" required />} />
      <Field label={t('cost')} control={<input className="control" name="cost" type="number" required defaultValue="1" min="0" max="1" step="any" />} />
      <Field label={t('capacity')} control={<input className="control" name="capacity" type="number" min="1" required defaultValue={1} />} />
    </CommandForm>}
  </details>
}
