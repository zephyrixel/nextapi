import { useTranslation } from 'react-i18next'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../../api/http'
import { ActionForm, Input, intent } from './shared'

export function Finance({ owner, group }: { owner: string; group: string }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const check = useQuery({
    queryKey: ['reconcile', owner],
    queryFn: ({ signal }) => api('reconcile', {}, signal),
  })
  async function refresh() {
    await Promise.all(['reconcile', 'wallet', 'plans'].map(item => cache.invalidateQueries({ queryKey: [item] })))
  }
  return (
    <details className="border-t border-subtle pt-4">
      <summary className="cursor-pointer font-semibold">{t('finance')}</summary>
      <div className="mt-4 grid gap-5">
        <ActionForm label={t('subscribe')} submit={async data => {
          await api('grantSubscription', {
            header: intent(),
            body: {
              user_id: String(data.get('member')), group_id: group, days: Number(data.get('days')),
              daily: { currency: 'USD', amount: String(data.get('daily')) }, timezone: String(data.get('zone')),
            },
          })
          await refresh()
        }}>
          <Input name="member" numeric />
          <Input name="days" initial="1" numeric />
          <Input name="daily" numeric />
          <Input name="zone" initial="UTC" />
        </ActionForm>
        <ActionForm label={t('adjust')} submit={async data => {
          await api('adjustBalance', { header: intent(), body: {
            owner_id: String(data.get('member')), reason: String(data.get('reason')),
            change: { currency: 'USD', amount: String(data.get('change')) },
          } })
          await refresh()
        }}>
          <Input name="member" numeric />
          <Input name="change" />
          <Input name="reason" />
        </ActionForm>
        {check.isError && <p role="alert">{t('unknown')}</p>}
        {check.data?.items.map(row => (
          <div key={row.owner_id} className="border-t border-subtle pt-3 tabular-nums">
            <strong>#{row.owner_id} · {t(row.matched ? 'balanced' : 'difference')}</strong>
            <p>{t('booked')} {row.booked} · {t('held')} {row.held} USD</p>
            {!row.matched && <p className="text-danger">{t('expected')} {row.expected_booked} / {row.expected_held}</p>}
          </div>
        ))}
      </div>
    </details>
  )
}

export function Plans({ owner }: { owner: string }) {
  const { t } = useTranslation('simulation')
  const query = useQuery({
    queryKey: ['plans', owner],
    queryFn: ({ signal }) => api('listSubscriptions', {}, signal),
  })
  return <>
    {query.isError && <p role="alert">{t('unknown')}</p>}
    {query.data?.items.map(row => (
      <div key={row.id} className="border-t border-subtle pt-3">
        <h3 className="font-semibold">{t('plan')} #{row.id} · {t('group')} {row.group_id}</h3>
        {row.windows.map(w => (
          <p key={w.dimension}>{t(w.dimension)} · {t('used')} {w.used.amount} / {w.limit.amount} · {t('held')} {w.held.amount} USD</p>
        ))}
        <time className="text-sm text-secondary" dateTime={row.valid_until}>{t('expires')} {new Date(row.valid_until).toLocaleString()}</time>
      </div>
    ))}
  </>
}
