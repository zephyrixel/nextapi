import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useAuthorization, useIntegrations } from '../../api/integrations'
import { Button } from '../../shared/ui/Button'
import { Monitor } from './Monitor'
import { AccountHealth } from './AccountHealth'
import { Notice } from '../../shared/ui/Notice'

export function AccountCard({ account }: { account: Schema['AccountView'] }) {
  const { t } = useTranslation('accounts')
  const { data, isError } = useIntegrations()
  const start = useAuthorization()
  const cache = useQueryClient()
  const path = { id: account.id }
  const connected = account.configured && account.access_mode === 'oauth'
  const status = useQuery({
    queryKey: ['authorization', account.id],
    queryFn: ({ signal }) => api('authorizationStatus', { path }, signal),
    enabled: connected,
    gcTime: 0,
  })
  const probe = useMutation({
    mutationFn: (operation: 'checkAccount' | 'refreshAccount') => api(operation, { path }),
    onSettled: () => Promise.all([status.refetch(), cache.invalidateQueries({ queryKey: ['accountMonitor', { path }] })]),
  })
  const pending = !account.enabled || probe.isPending || start.isPending
  return (
    <li className="panel grid min-w-0 grid-cols-1 content-start gap-4 [overflow-wrap:anywhere]">
      <h2 className="text-lg font-semibold">{account.name} · {account.platform}</h2>
      <div className="flex flex-wrap gap-2">
        {data?.providers.filter(p => p.platform === account.platform).map(({ name }) => (
          <Button key={name} intent="primary" label={t('connect', { name })} disabled={pending}
            onClick={() => start.mutate({ path: { provider: name }, body: { purpose: 'account', account_id: account.id } })} />
        ))}
        {connected && <>
          <Button intent="secondary" disabled={pending} label={t('probe')} onClick={() => probe.mutate('checkAccount')} />
          <Button intent="secondary" disabled={pending} label={t('refresh')} onClick={() => probe.mutate('refreshAccount')} />
        </>}
      </div>
      {connected && status.isPending && <p role="status">{t('loading', { ns: 'app' })}</p>}
      {status.isSuccess && <AccountHealth status={status.data} />}
      {account.access_mode === 'oauth' && <Monitor id={account.id} />}
      {!account.enabled && <p>{t('readonly')}</p>}
      {(isError || start.isError || probe.isError || status.isError) && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
    </li>
  )
}
