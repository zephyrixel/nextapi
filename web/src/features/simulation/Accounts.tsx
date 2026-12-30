import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { ActionForm, Input, intent } from './shared'
import { Switch } from '../../shared/ui/Switch'
import { BatchCapacity } from './BatchCapacity'

export function Accounts({ owner, group }: { owner: string; group: Schema['GroupView'] }) {
  const { t } = useTranslation('simulation')
  const [failed, setFailed] = useState(false)
  const accounts = useQuery({
    queryKey: ['accounts', owner],
    queryFn: ({ signal }) => api('listAccounts', {}, signal),
  })
  const rows = accounts.data?.items.filter(a => a.group_ids.includes(group.id)) ?? []
  return (
    <section className="grid min-w-0 content-start gap-4">
      <h3 className="font-semibold">{t('accounts')}</h3>
      <ActionForm label={t('add')} submit={async data => {
        await api('createAccount', {
          header: intent(),
          body: {
            name: String(data.get('name')), capacity: Number(data.get('capacity')), group_ids: [group.id],
            platform: group.platform, access_mode: 'local', enabled: true, cost_multiplier: '0.5',
          },
        })
        await accounts.refetch()
      }}>
        <Input name="name" />
        <Input name="capacity" initial="4" numeric />
      </ActionForm>
      {rows.map(row => (
        <Switch key={row.id} label={row.name+' · #'+row.id+' · '+row.capacity} checked={row.enabled} onCheckedChange={async enabled => {
          setFailed(false)
          try {
            await api('updateAccount', { path: { id: row.id }, header: { ...intent(), 'If-Match': '"'+row.revision+'"' }, body: { enabled } })
          } catch { setFailed(true) }
          await accounts.refetch()
        }} />
      ))}
      {rows.length > 1 && <BatchCapacity accounts={rows} refresh={accounts.refetch} />}
      {(failed || accounts.isError) && <p role="alert">{t('unknown')}</p>}
    </section>
  )
}
