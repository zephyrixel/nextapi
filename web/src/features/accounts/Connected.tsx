import { CreateAccount } from './Create'
import { Capacity } from './Capacity'
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { Notice } from '../../shared/ui/Notice'
import { AccountCard } from './AccountCard'

export function Connected() {
  const { t } = useTranslation('accounts')
  const accounts = useQuery({ queryKey: ['accounts'], queryFn: ({ signal }) => api('listAccounts', {}, signal), gcTime: 0 })
  if (accounts.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (accounts.isError) return <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />
  return (
    <section className="grid grid-cols-1 gap-5">
      <h1 className="page-title">{t('title')}</h1>
      <CreateAccount />
      {!!accounts.data.items.length && <Capacity accounts={accounts.data.items} />}
      {accounts.data.items.length === 0 && <p>{t('emptyList')}</p>}
      <ul className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        {accounts.data.items.map(account => <AccountCard key={account.id} account={account} />)}
      </ul>
    </section>
  )
}
