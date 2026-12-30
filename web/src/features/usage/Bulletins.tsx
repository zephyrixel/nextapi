import { useMutation, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

export function Bulletins() {
  const { t } = useTranslation('usage')
  const announcements = useQuery({
    queryKey: ['announcements'], queryFn: ({ signal }) => api('announcements', {}, signal), gcTime: 0,
  })
  const mark = useMutation({
    mutationFn: ({ id, revision }: Schema['Bulletin']) => api('readAnnouncement', {
      path: { id }, header: { 'If-Match': JSON.stringify(revision) },
    }),
    onSettled: () => { void announcements.refetch() },
  })
  if (announcements.isError || mark.isError) return <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />
  if (!announcements.data?.items.length) return null
  return <section className="panel grid gap-4">
    <h2 className="text-lg font-semibold">{t('announcements')}</h2>
    {announcements.data.items.map(row => <article key={row.id} className="grid gap-2 [overflow-wrap:anywhere]">
      <h3 className="font-medium">{row.title}</h3>
      <p className="whitespace-pre-wrap text-sm">{row.body}</p>
      {row.seen ? <span className="text-sm text-secondary">{t('seen')}</span> :
        <Button intent="secondary" label={t('mark')} disabled={mark.isPending} onClick={() => mark.mutate(row)} />}
    </article>)}
  </section>
}
