import { useIntegrations } from '../../api/integrations'
import { EmailForm } from './Email'
import { External } from './External'
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Navigate, Link } from 'react-router'
import { api } from '../../api/http'

export function SiteHome() {
  const { t } = useTranslation('auth')
  const site = useQuery({ queryKey: ['publicSite'], queryFn: ({ signal }) => api('publicSite', {}, signal) })
  const content = useQuery({ queryKey: ['publicContent'], queryFn: ({ signal }) => api('publicContent', {}, signal) })
  if (content.data?.admin_only) return <Navigate to="/login" replace />
  if (!site.data) return <p role="status">{t(site.isPending ? 'loading' : 'unavailable', { ns: 'app' })}</p>
  return <section className="panel mx-auto grid max-w-xl gap-5">
    {content.data?.icon && <img className="size-14" src={content.data.icon} alt="" referrerPolicy="no-referrer" />}
    <h1 className="page-title break-words">{site.data.title}</h1>
    <p>{t('apiBase')}</p>
    <code className="select-all break-all">{location.origin}/v1</code>
    <nav className="flex flex-wrap gap-4 text-action underline">
      <Link to="/key-usage">{t('selfCheck')}</Link>
      <Link to="/models">{t('models')}</Link>
      <Link to="/login">{t('signIn')}</Link>
      {site.data.registration_open && <Link to="/register">{t('new')}</Link>}
    </nav>
    {content.data?.documents.map((doc, index) => <details key={index}>
      <summary>{doc.title}</summary><p className="whitespace-pre-wrap break-words">{doc.body}</p>
    </details>)}
    {content.data?.contact && <address className="break-all">{content.data.contact}</address>}
  </section>
}

export function Registration() {
  const options = useIntegrations()
  return <section className="panel mx-auto grid max-w-md gap-6">
    {options.data?.email_registration && <EmailForm purpose="register" />}
    <External purpose="register" />
  </section>
}

export { ExternalReturn } from './ExternalReturn'

export { Recovery } from './Email'

export function BindDecision() {
  return null
}

export { Catalog } from './Catalog'

export function PublicPage() {
  return null
}
