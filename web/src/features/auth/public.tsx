import { useIntegrations } from '@/api/integrations'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { EmailForm } from './Email'
import { External } from './External'

export function Registration() {
  const { t } = useTranslation('auth')
  const options = useIntegrations()
  const email = options.isSuccess && options.data.email_registration
  const external = options.isSuccess && options.data.providers.some(provider => !provider.platform && provider.registration)
  const providers = external && <External purpose="register" />
  return <section className="panel mx-auto grid max-w-md gap-5">
    <h1 className="page-title">{t('new')}</h1>
    <RequestStatus state={options} />
    {email ? <EmailForm purpose="register" key={options.data?.terms_revision}>{providers}</EmailForm> : providers}
    {options.isSuccess && !email && !external && <p role="status">{t('closed')}</p>}
    <Link to="/login">{t('back')}</Link>
  </section>
}

export { ExternalReturn, BindDecision } from './ExternalReturn'
export { Recovery } from './Email'
export { Catalog } from './Catalog'
export { SiteHome, PublicPage } from './SiteHome'
