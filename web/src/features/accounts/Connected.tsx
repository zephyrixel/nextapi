import { useMutation, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useAuthorization, useIntegrations } from '../../api/integrations'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

function Account({ account }: { account: Schema['AccountView'] }) {
  const { t } = useTranslation('accounts')
  const { data, isError } = useIntegrations()
  const start = useAuthorization()
  const path = { id: account.id }
  const probe = useMutation({
    mutationFn: (operation: 'checkAccount' | 'refreshAccount') => api(operation, { path }),
  })
  const pending = !account.enabled || probe.isPending || start.isPending
  return (
    <li className="panel grid gap-3">
      <h2 className="font-semibold">{account.name} · {account.platform}</h2>
      <div className="flex flex-wrap gap-2">
        {data?.providers.filter(p => p.platform === account.platform).map(({ name }) => (
          <Button key={name} intent="primary" label={t('connect', { name })} disabled={pending}
            onClick={() => start.mutate({ path: { provider: name }, body: { purpose: 'account', account_id: account.id } })} />
        ))}
        {account.configured && account.access_mode === 'oauth' && <>
          <Button intent="secondary" disabled={pending} label={t('probe')} onClick={() => probe.mutate('checkAccount')} />
          <Button intent="secondary" disabled={pending} label={t('refresh')} onClick={() => probe.mutate('refreshAccount')} />
        </>}
      </div>
      {probe.data && <p role="status">{probe.data.status} · {t('expires')} {new Date(probe.data.expires_at).toLocaleString()}</p>}
      {!account.enabled && <p>{t('readonly')}</p>}
      {(isError || start.isError || probe.isError) && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
    </li>
  )
}

export function Connected() {
  const { t } = useTranslation('accounts')
  const accounts = useQuery({ queryKey: ['accounts'], queryFn: ({ signal }) => api('listAccounts', {}, signal), gcTime: 0 })
  if (accounts.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (!accounts.data) return <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />
  return <section className="grid gap-4">
    <h1 className="page-title">{t('title')}</h1>
    {accounts.data.items.length === 0 && <p>{t('emptyList')}</p>}
    <ul className="grid gap-3">{accounts.data.items.map(a => <Account key={a.id} account={a} />)}</ul>
  </section>
}
