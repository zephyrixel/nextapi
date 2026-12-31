import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link, useParams } from 'react-router'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { JobItems } from './JobItems'
import { useJobs } from './queries'
import type { JobItem } from './types'

export function JobList() {
  const { t, i18n } = useTranslation('jobs')
  const { id } = useParams()
  const jobs = useJobs(id)
  const groups = new Map<string, JobItem[]>()
  if (jobs.isSuccess) {
    for (const item of jobs.data) {
      if (id && id !== item.batch_id) continue
      const batch = groups.get(item.batch_id) ?? []
      batch.push(item)
      groups.set(item.batch_id, batch)
    }
  }
  return <div className="mx-auto grid max-w-5xl gap-4">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 className="page-title">{t(id ? 'detail' : 'title')}</h1>
        <p className="text-sm text-muted-foreground">{t(id ? 'guide' : 'scope')}</p>
      </div>
      {id ? <Link to="/jobs">{t('title')}</Link> : <Link className="primary-link" to="/jobs/new">{t('new')}</Link>}
    </header>
    <div className="flex flex-wrap items-center justify-between gap-2">
      {jobs.isSuccess && <p className="text-sm text-muted-foreground">
        {t('updated')} {formatInstant(jobs.dataUpdatedAt, i18n.language)}
      </p>}
      <Button intent="secondary" label={t('retry')} busy={jobs.isFetching} onClick={() => void jobs.refetch()} />
    </div>
    <RequestStatus state={jobs} />
    {jobs.isSuccess && !groups.size && <Notice kind="info" title={t(id ? 'missing' : 'app:empty')}
      action={<Link to="/batch-image">{t('guideTitle')}</Link>} />}
    {[...groups].map(([key, items]) => <JobItems key={key} detail={!!id} items={items} refreshing={jobs.isFetching} />)}
  </div>
}

export { JobList as JobDetail }
export { JobCreate } from './JobCreate'
