import { useState } from 'react'
import { Legal } from './Legal'
import { useTranslation } from 'react-i18next'
import { EmailForm } from './Email'
import { Link } from 'react-router'
import { useAuthorization, useIntegrations } from '../../api/integrations'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

type ExternalProps = { purpose: 'login' | 'register'; linked?: never } | { purpose: 'bind'; linked: string[] }

export function External({ purpose, linked }: ExternalProps) {
  const { t } = useTranslation('auth')
  const options = useIntegrations()
  const start = useAuthorization()
  const [revision, setRevision] = useState<string | null>(null)
  const providers = options.data?.providers.filter(p => !p.platform && (purpose !== 'register' || p.registration))
  return (
    <div className="grid grid-cols-1 gap-3 [overflow-wrap:anywhere]">
      {purpose !== 'bind' && !!providers?.length && <Legal accept={setRevision} />}
      {providers?.map(({ name }) => linked?.includes(name)
        ? <p key={name}>{t('linked', { name })}</p>
        : <Button key={name} intent="secondary" disabled={start.isPending} label={t(purpose, { name })}
            onClick={() => start.mutate({ path: { provider: name }, body: { purpose, ...(revision && { terms_revision: revision }) } })} />)}
      {(start.isError || options.isError) && <Notice kind="danger" title={t('failed')} />}
      {purpose === 'login' && (options.data?.email_registration || providers?.some(p => p.registration)) && <Link to="/register">{t('new')}</Link>}
      {purpose === 'login' && options.data?.email_recovery && <Link to="/recovery">{t('recover')}</Link>}
      {purpose !== 'login' && <Link to="/login">{t('back')}</Link>}
    </div>
  )
}

export function Registration() {
  const options = useIntegrations()
  return <section className="panel mx-auto grid max-w-md gap-6">
    {options.data?.email_registration && <EmailForm purpose="register" />}
    <External purpose="register" />
  </section>
}
