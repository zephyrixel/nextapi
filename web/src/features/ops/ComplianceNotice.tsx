import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { request, requestError } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'

export function ComplianceNotice() {
  const cache = useQueryClient()
  const { t, i18n } = useTranslation('ops')
  const policy = useQuery({
    queryKey: ['getCompliance'],
    queryFn: async ({ signal }) => {
      const result = await request('getCompliance', {}, signal)
      if (result.kind === 'success') return result.data
      if (result.kind === 'rejected' && result.status === 404) return null
      throw requestError(result)
    },
    gcTime: 0,
  })
  const confirm = useMutation({
    gcTime: 0,
    mutationFn: (revision: string) => request('confirmCompliance', { body: { revision } }),
    onSuccess: async result => {
      if (result.kind === 'success') void cache.invalidateQueries({ queryKey: ['admin', 'listAudit'] })
      await policy.refetch()
    },
  })
  if (policy.isPending) return <p role="status">{t('app:loading')}</p>
  if (policy.isError) return <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />
  if (!policy.data) return null
  const { notice, revision, confirmed_at } = policy.data
  const result = confirm.data
  return (
    <section className="panel grid min-w-0 content-start gap-4">
      <h2 className="text-lg font-semibold">{t('notice')} · {t('revision')} {revision}</h2>
      <p className="whitespace-pre-wrap [overflow-wrap:anywhere]">{notice}</p>
      {confirmed_at
        ? <p role="status">{t('accepted', { time: formatInstant(confirmed_at, i18n.language) })}</p>
        : <>
          {result && result.kind !== 'success' && <Notice kind="danger"
            title={result.kind === 'rejected' && result.status === 412 ? t('changed') : t('unavailable', { ns: 'app' })} />}
          <Button intent="primary" label={t('confirm')} busy={confirm.isPending} disabled={policy.isFetching}
            onClick={() => confirm.mutate(revision)} />
        </>}
    </section>
  )
}
