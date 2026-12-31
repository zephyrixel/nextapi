import { useState } from 'react'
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
    {providers.data?.providers.filter(p => p.platform === account.platform).map(({ name, setup_only }) =>
      <Button key={name} intent="secondary" label={t(setup_only ? 'setupOnly' : 'connect', { name })} disabled={!account.enabled || start.isPending}
        onClick={() => start.mutate({ path: { provider: name }, body: { purpose: 'account', account_id: account.id } })} />)}
    {account.configured && <>
      <ReadState query={status} />
      {status.data && <AccountHealth id={account.id} status={status.data} />}
      {account.enabled && account.platform === 'claude' && <ResetCredit key={account.id} id={account.id} />}
      {account.enabled && <div className="flex flex-wrap gap-2">
        <Command op="checkAccount" repeatable successLabel={t('checkedNow')} label={t('probe')} params={() => ({ path })} invalidate={['authorizationStatus', 'accountMonitor']} />
        <Command op="refreshAccount" repeatable successLabel={t('checkedNow')} label={t('refresh')} params={() => ({ path })} invalidate={['authorizationStatus', 'accountMonitor']} />
        <Command op="disconnectAccount" danger label={t('disconnect')} confirm={t('disconnectConfirm', { name: account.name })}
          params={() => ({ path })} invalidate={['listAccounts', 'getAccount', 'authorizationStatus']} />
      </div>}
    </>}
  </>
}

function ResetCredit({ id }: { id: string }) {
  const { t } = useTranslation('accounts')
  const [requested, setRequested] = useState(false)
  const [outcome, setOutcome] = useState('')
  const path = { id }
  const offer = useResource('getResetCredit', { path }, requested)
  const ticket = offer.data?.ticket
  return <section className="grid gap-2">
    <Button intent="secondary" label={t('checkCredit')} busy={offer.isFetching}
      onClick={() => { setOutcome(''); if (requested) void offer.refetch(); else setRequested(true) }} />
    {requested && <ReadState query={offer} />}
    {offer.data && <p>{t('availableCredit', { count: offer.data.remaining })}</p>}
    {ticket && !outcome && <Command key={ticket} op="redeemResetCredit" danger label={t('useCredit')}
      confirm={t('creditConfirm', { id })} disabled={offer.isFetching}
      invalidate={['getResetCredit', 'authorizationStatus', 'accountMonitor']}
      params={(_, header) => ({ path, header, body: { ticket, confirm: true } })}
      onDone={result => setOutcome(result.outcome)} successLabel={t('creditChecked')} />}
    {outcome && <p role="status">{t('creditResult.' + outcome)}</p>}
  </section>
}
