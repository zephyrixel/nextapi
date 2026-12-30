import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api } from '../../api/http'
import { useAuthorization, useIntegrations } from '../../api/integrations'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'

export function External({ purpose }: { purpose: 'login' | 'register' | 'bind' }) {
  const { t } = useTranslation('auth')
  const options = useIntegrations()
  const start = useAuthorization()
  const providers = options.data?.providers.filter(p => !p.platform && (purpose !== 'register' || p.registration))
  return (
    <div className="grid gap-3">
      {providers?.map(({ name }) => (
        <Button key={name} intent="secondary" disabled={start.isPending} label={t(purpose, { name })}
          onClick={() => start.mutate({ path: { provider: name }, body: { purpose } })} />
      ))}
      {(start.isError || options.isError) && <Notice kind="danger" title={t('failed')} />}
      {purpose === 'login' && providers?.some(p => p.registration) && <Link to="/register">{t('new')}</Link>}
      {purpose !== 'login' && <Link to="/login">{t('back')}</Link>}
    </div>
  )
}

export function Registration() {
  return <section className="panel mx-auto max-w-md"><External purpose="register" /></section>
}

export function ExternalReturn() {
  const { t } = useTranslation('auth')
  const session = useQuery({ queryKey: ['currentUser'], queryFn: ({ signal }) => api('currentUser', {}, signal), gcTime: 0 })
  if (session.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (!session.data) return <Link to="/login">{t('back')}</Link>
  return (
    <section className="panel mx-auto grid max-w-md gap-4">
      <h1 className="page-title">{session.data.display_name}</h1>
      <Link to="/purchase">{t('purchase')}</Link>
      {session.data.actions.includes('publish') && <Link to="/admin/accounts">{t('accounts')}</Link>}
      <External purpose="bind" />
    </section>
  )
}
