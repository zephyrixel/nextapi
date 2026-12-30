import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { Plans } from './Finance'

export function Wallet({ owner }: { owner: string }) {
  const { t } = useTranslation('simulation')
  const wallet = useQuery({
    queryKey: ['wallet', owner],
    queryFn: ({ signal }) => api('getWallet', {}, signal),
  })
  return (
    <section className="panel grid content-start gap-4">
      <h2 className="text-lg font-semibold">{t('balance')}</h2>
      {wallet.isError && <p role="alert">{t('failed')}</p>}
      {wallet.data && (
        <dl className="flex flex-wrap gap-x-8 gap-y-3">
          {(['available', 'held'] as const).map(field => (
            <div key={field}>
              <dt className="text-sm text-secondary">{t(field)} · {wallet.data.currency}</dt>
              <dd className="text-2xl font-semibold tabular-nums">{wallet.data[field]}</dd>
            </div>
          ))}
        </dl>
      )}
      <Plans owner={owner} />
    </section>
  )
}
