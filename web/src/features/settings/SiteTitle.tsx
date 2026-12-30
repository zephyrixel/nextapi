import { useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { useRead } from '../../api/useRead'
import { CommandForm } from '../../shared/ui/CommandForm'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function SiteTitle() {
  const { t } = useTranslation('settings')
  const path = { section: 'site' } as const
  const site = useRead('getSettings', { path })
  const cache = useQueryClient()
  const title = site.data?.fields.find(f => f.name === 'title')
  const revision = site.data?.revision
  return <section className="panel grid gap-3">
    <RequestStatus state={site} />
    {revision && title?.kind === 'value' && typeof title.value === 'string' &&
      <CommandForm key={revision} label={t('saveTitle')} submit={async (data, header) => {
        try {
          await api('updateSettings', {
            path, header: { ...header, 'If-Match': '"' + revision + '"' },
            body: { fields: [{ name: 'title', change: { mode: 'set', value: String(data.get('title')) } }] },
          })
          await cache.invalidateQueries({ queryKey: ['publicSite'] })
        } finally {
          await site.refetch()
        }
      }}>
        <Field label={t('siteTitle')} control={<input className="control" name="title" defaultValue={title.value} required />} />
      </CommandForm>}
  </section>
}
