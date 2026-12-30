import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

export function Bulletins() {
  const { t } = useTranslation('usage')
  const announcements = useRead('announcements', {})
  const mark = useMutation({
    mutationFn: ({ id, revision }: Schema['Bulletin']) => api('readAnnouncement', {
      path: { id }, header: { 'If-Match': JSON.stringify(revision) },
    }),
    onSettled: () => announcements.refetch(),
  })
  if (announcements.isError) return <Notice kind="danger" title={t('app:unavailable')}
    action={<Button label={t('retry')} intent="secondary" onClick={() => void announcements.refetch()} />} />
  if (announcements.isPending) return <p role="status">{t('app:loading')}</p>
  return <section className="panel grid gap-4">
    <h2 className="text-lg font-semibold">{t('announcements')}</h2>
    {mark.isError && <Notice kind="danger" title={t('app:unavailable')} />}
    {!announcements.data.items.length && <p>{t('app:empty')}</p>}
    {announcements.data.items.map(row => <article key={row.id} className="grid gap-2 [overflow-wrap:anywhere]">
      <h3 className="font-medium">{row.title}</h3>
      <p className="whitespace-pre-wrap text-sm">{row.body}</p>
      {row.seen ? <span className="text-sm text-muted-foreground">{t('seen')}</span> :
        <Button intent="secondary" label={t('mark')} disabled={mark.isPending || announcements.isFetching} onClick={() => mark.mutate(row)} />}
    </article>)}
  </section>
}
