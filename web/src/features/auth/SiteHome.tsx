import { useQuery } from '@tanstack/react-query'
import { ArrowRight, Images, Layers, Gauge } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, useLocation, useParams } from 'react-router'
import { api, type Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { RequestStatus } from '@/shared/ui/RequestStatus'

const destinations = [
  { path: '/models', title: 'models', description: 'modelsIntro', icon: Layers },
  { path: '/batch-image', title: 'batch', description: 'batchIntro', icon: Images },
  { path: '/key-usage', title: 'selfCheck', description: 'usageIntro', icon: Gauge },
]

function Documents({ documents }: { documents: Schema['Document'][] }) {
  const { t } = useTranslation('auth')
  const published = documents.filter(doc => doc.published)
  if (!published.length) return null
  return <section className="grid gap-3">
    <h2 className="text-lg font-semibold">{t('documents')}</h2>
    <div className="divide-y rounded-panel border bg-card px-4">
      {published.map(doc => <Link key={doc.id} to={`/pages/${doc.id}`}
        className="flex min-h-touch items-center justify-between gap-3 break-words py-3 font-medium">
        {doc.title}<ArrowRight aria-hidden className="size-4 shrink-0" />
      </Link>)}
    </div>
  </section>
}

export function SiteHome() {
  const { t } = useTranslation('auth')
  const site = useQuery({ queryKey: ['publicSite'], queryFn: ({ signal }) => api('publicSite', {}, signal) })
  const content = useQuery({ queryKey: ['publicContent'], queryFn: ({ signal }) => api('publicContent', {}, signal) })
  if (content.data?.admin_only) return <Navigate to="/login" replace />
  return <div className="mx-auto grid max-w-5xl gap-6 py-4 md:py-8">
    <header className="grid gap-3">
      {content.data?.icon && <img className="size-14" src={content.data.icon} alt="" referrerPolicy="no-referrer" />}
      <h1 className="page-title">{site.data?.title ?? t('app:title')}</h1>
      {content.data?.contact && <address className="text-muted-foreground not-italic">{content.data.contact}</address>}
      <p>{t('apiBase')} · <code className="select-all text-sm">{location.origin}/v1</code></p>
    </header>
    <RequestStatus state={site} />
    <RequestStatus state={content} />
    {(site.isError || content.isError) && <Button label={t('retry')} intent="secondary"
      onClick={() => { void site.refetch(); void content.refetch() }} />}
    {content.isSuccess && <>
      <nav className="grid gap-4 md:grid-cols-3" aria-label={t('explore')}>
        {destinations.map(({ path, title, description, icon: Icon }) => <Link to={path} key={path}
          className="nav-card panel grid content-start gap-3 hover:border-input">
          <Icon aria-hidden className="size-5" />
          <span className="flex items-center justify-between gap-2 font-medium">
            {t(title)}<ArrowRight className="size-4 shrink-0" aria-hidden />
          </span>
          <span className="text-sm text-muted-foreground">{t(description)}</span>
        </Link>)}
      </nav>
      <div className="flex flex-wrap items-center gap-4">
        <Link className="primary-link" to="/login">{t('signIn')}</Link>
        {site.data?.registration_open && <Link to="/register">{t('new')}</Link>}
      </div>
      <Documents documents={content.data.documents} />
    </>}
  </div>
}

export function PublicPage() {
  const { t } = useTranslation('auth')
  const { state } = useLocation()
  const { id } = useParams()
  const content = useRead('publicContent', {})
  if (content.data?.admin_only) return <Navigate to="/login" replace />
  const page = content.data?.documents.find(doc => doc.published && doc.id === id)
  return <article className="mx-auto grid max-w-prose gap-4">
    <h1 className="page-title">{page?.title ?? t('documents')}</h1>
    <RequestStatus state={content} />
    {content.isSuccess && !page && <p role="status">{t('pageMissing')}</p>}
    {page && <>
      {page.body.split(/\n{2,}/).map((block, index) => block.startsWith('## ')
        ? <h2 key={index} className="text-xl font-semibold">{block.slice(3)}</h2>
        : <p key={index} className="whitespace-pre-wrap break-words leading-7">{block}</p>)}
      {page.has_image && <img className="h-auto w-full rounded-panel" loading="lazy" alt={page.title}
        src={`/api/v2/public/documents/${page.id}/image`} />}
    </> }
    {state?.from === '/login' ? <Link to="/login">{t('back')}</Link> : <Link to="/home">{t('app:backToHome')}</Link>}
  </article>
}
