import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { useAuthorization, useIntegrations } from '../../api/integrations'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

type ExternalProps = { purpose: 'login' | 'register'; linked?: never } | { purpose: 'bind'; linked: string[] }

export function External({ purpose, linked }: ExternalProps) {
  const { t } = useTranslation('auth')
  const options = useIntegrations()
  const start = useAuthorization()
  const providers = options.data?.providers.filter(p => !p.platform && (purpose !== 'register' || p.registration))
  return (
    <div className="grid grid-cols-1 gap-3 [overflow-wrap:anywhere]">
      {providers?.map(({ name }) => linked?.includes(name)
        ? <p key={name}>{t('linked', { name })}</p>
        : <Button key={name} intent="secondary" disabled={start.isPending} label={t(purpose, { name })}
            onClick={() => start.mutate({ path: { provider: name }, body: { purpose } })} />)}
      {(start.isError || options.isError) && <Notice kind="danger" title={t('failed')} />}
      {purpose === 'login' && providers?.some(p => p.registration) && <Link to="/register">{t('new')}</Link>}
      {purpose !== 'login' && <Link to="/login">{t('back')}</Link>}
    </div>
  )
}

export function Registration() {
  return <section className="panel mx-auto max-w-md"><External purpose="register" /></section>
}
