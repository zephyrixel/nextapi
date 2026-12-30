import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api } from '../../api/http'

export function SiteHome() {
  const { t } = useTranslation('auth')
  const site = useQuery({ queryKey: ['publicSite'], queryFn: ({ signal }) => api('publicSite', {}, signal) })
  if (!site.data) return <p role="status">{t(site.isPending ? 'loading' : 'unavailable', { ns: 'app' })}</p>
  return <section className="panel mx-auto grid max-w-xl gap-5">
    <h1 className="page-title break-words">{site.data.title}</h1>
    <p>{t('apiBase')}</p>
    <code className="select-all break-all">{location.origin}/v1</code>
    <nav className="flex flex-wrap gap-4 text-action underline">
      <Link to="/key-usage">{t('selfCheck')}</Link>
      <Link to="/models">{t('models')}</Link>
      <Link to="/login">{t('signIn')}</Link>
      {site.data.registration_open && <Link to="/register">{t('new')}</Link>}
    </nav>
  </section>
}

export { SignIn } from './SignIn'

export { Registration } from './External'
export { ExternalReturn } from './ExternalReturn'

export { Recovery } from './Email'

export function BindDecision() {
  return null
}

export { Catalog } from './Catalog'

export function PublicPage() {
  return null
}
