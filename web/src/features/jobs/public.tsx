import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'
import { useRead } from '@/api/useRead'
import { RequestStatus } from '@/shared/ui/RequestStatus'

export function BatchGuide() {
  const { t } = useTranslation('jobs')
  const content = useRead('publicContent', {})
  const [params] = useSearchParams()
  const section = params.get('section')
  const steps = ['choose', 'describe', 'collect'] as const
  const visible = steps.filter(key => !section || section === key)
  const models = [...new Set(content.data?.prices.filter(p => p.dimension === 'images').map(p => p.model))]
  if (!visible.length) return <article className="panel"><h1>{t('missingSection')}</h1>
    <Link to="/batch-image">{t('guideTitle')}</Link></article>
  return <article className="panel mx-auto grid max-w-2xl gap-5">
    <h1 className="page-title">{t('guideTitle')}</h1>
    <p className="text-muted-foreground">{t('conditions')}</p>
    <RequestStatus state={content} />
    {content.data && <div className="grid gap-2 rounded-control bg-muted p-3">
      <p>{t('publishedLimits', { max: content.data.batch_limit, bytes: content.data.prompt_bytes })}</p>
      <p>{t('publishedModels')} · {models.join(', ') || t('checkGroup')}</p>
    </div>}
    <ol className="grid list-decimal gap-4 pl-5 marker:text-muted-foreground">
      {visible.map(step => <li key={step} className="pl-2">
        <h2 className="text-lg font-semibold"><Link to={'?section=' + step}>{t(step)}</Link></h2>
        <p>{t(step + 'Help')}</p>
      </li>)}
    </ol>
    <p className="border-t pt-4 text-sm text-muted-foreground">{t('billing')}</p>
    {section && <Link to="/batch-image">{t('guideTitle')}</Link>}
    <nav className="flex flex-wrap items-center gap-4">
      <Link className="primary-link" to="/jobs/new">{t('new')}</Link>
      <Link to="/jobs">{t('title')}</Link>
    </nav>
  </article>
}
