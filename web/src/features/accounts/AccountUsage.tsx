import { useTranslation } from 'react-i18next'
import { Clock, Command, Details, ReadState, useResource } from '@/features/ops/admin'

export default function AccountUsage({ id }: { id: string }) {
  const { t } = useTranslation(['accounts', 'billing'])
  const activity = useResource('accountActivity', { query: { ids: id } })
  const limits = useResource('accountLimits', { path: { id } })
  const row = activity.data?.find(item => item.id === id)
  return <section className="grid gap-3 border-t pt-4">
    <ReadState query={activity} />
    {row ? <Details items={[
      [t('inUse'), row.active + ' / ' + row.capacity],
      [t('attempts'), row.attempts], [t('checked'), <Clock value={row.checked_at} />],
    ]} /> : activity.isSuccess && <p>{t('app:empty')}</p>}
    <h3 className="font-semibold">{t('localLimit')}</h3>
    <ReadState query={limits} />
    {limits.data?.length === 0 && <p>{t('app:empty')}</p>}
    {limits.data?.map(({ id: limit, period, ceiling }) => <div key={limit} className="flex flex-wrap items-center justify-between gap-2">
      <span>{t('billing:' + period)} · {ceiling.amount} {ceiling.currency}</span>
      <Command op="resetAccountLimit" action="reset_account_limit" label={t('resetLocal')} danger
        confirm={t('confirmLocal', { id, period: t('billing:' + period), amount: ceiling.amount })}
        invalidate={['accountLimits', 'reconcileWindows']}
        params={(_, header) => ({ header, path: { id, limit } })} />
    </div>)}
  </section>
}
