import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { Button } from '../../shared/ui/Button'

export function History({ owner, selected, select }: {
  owner: string
  selected: string
  select: (id: string) => void
}) {
  const { t } = useTranslation('simulation')
  const list = useQuery({
    queryKey: ['usage', owner],
    queryFn: ({ signal }) => api('listUsage', { query: { limit: 10 } }, signal),
  })
  const detail = useQuery({
    queryKey: ['call', owner, selected],
    queryFn: ({ signal }) => api('getCall', { path: { id: selected } }, signal),
    enabled: !!selected,
  })
  return (
    <section className="panel grid gap-4">
      <h2 className="text-lg font-semibold">{t('history')}</h2>
      {detail.data && (
        <p className="rounded-control bg-canvas p-3" role="status">
          {t('call')} #{detail.data.id} · {t(detail.data.billing_status)} · {detail.data.amount ?? '—'} {detail.data.currency}
          {detail.data.cached_input_tokens != null && <span> · {t('cachedInput')} {detail.data.cached_input_tokens}</span>}
          {detail.data.service_tier && <span> · {t('serviceTier')} {detail.data.service_tier}</span>}
          {detail.data.units?.map(u => <span key={u.dimension}> · {u.value} {u.dimension === 'input_tokens' ? t('inputTokens')
            : u.dimension === 'output_tokens' ? t('outputTokens') : u.unit}</span>)}
        </p>
      )}
      {(detail.isError || list.isError) && <p role="alert">{t('unknown')}</p>}
      {list.data?.items.length === 0 && <p className="text-secondary">{t('empty')}</p>}
      {list.data?.items.map(row => (
        <div key={row.id} className="flex flex-wrap items-center justify-between gap-2 border-t border-subtle pt-3">
          <span className="wrap-anywhere">#{row.id} · {row.model} · {t(row.billing_status)}</span>
          <Button label={t('details')} intent="secondary" onClick={() => select(row.id)} />
        </div>
      ))}
    </section>
  )
}
