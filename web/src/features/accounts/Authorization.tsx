import { useTranslation } from 'react-i18next'
import { useAuthorization, useIntegrations } from '@/api/integrations'
import type { Schema } from '@/api/http'
import { Command, ReadState, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { AccountHealth } from './AccountHealth'

export default function Authorization({ account }: { account: Schema['AccountView'] }) {
  const { t } = useTranslation('accounts')
  const providers = useIntegrations()
  const start = useAuthorization()
  const path = { id: account.id }
  const status = useResource('authorizationStatus', { path }, account.configured)
  return <>
    <ReadState query={providers} /><RequestStatus state={start} />
    {!account.enabled && <p>{t('readonly')}</p>}
    {providers.data?.providers.filter(p => p.platform === account.platform).map(({ name }) =>
      <Button key={name} intent="secondary" label={t('connect', { name })} disabled={!account.enabled || start.isPending}
        onClick={() => start.mutate({ path: { provider: name }, body: { purpose: 'account', account_id: account.id } })} />)}
    {account.configured && <>
      <ReadState query={status} />
      {status.data && <AccountHealth id={account.id} status={status.data} />}
      {account.enabled && <div className="flex flex-wrap gap-2">
        <Command op="checkAccount" repeatable successLabel={t('checkedNow')} label={t('probe')} params={() => ({ path })} invalidate={['authorizationStatus', 'accountMonitor']} />
        <Command op="refreshAccount" repeatable successLabel={t('checkedNow')} label={t('refresh')} params={() => ({ path })} invalidate={['authorizationStatus', 'accountMonitor']} />
        <Command op="disconnectAccount" danger label={t('disconnect')} confirm={t('disconnectConfirm', { name: account.name })}
          params={() => ({ path })} invalidate={['listAccounts', 'getAccount', 'authorizationStatus']} />
      </div>}
    </>}
  </>
}
