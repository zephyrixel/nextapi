import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api } from '../../api/http'
import { VerifySignIn } from './VerifySignIn'
import { Organization } from './Organization'
import { External } from './External'
import { Notice } from '../../shared/ui/Notice'

export function ExternalReturn() {
  if (new URLSearchParams(location.search).get('step') === 'challenge') {
    return <VerifySignIn otp flow="external" back={() => location.replace('/login')} />
  }
  return <SignedIn />
}

function SignedIn() {
  const { t } = useTranslation('auth')
  const session = useQuery({ queryKey: ['currentUser'], queryFn: ({ signal }) => api('currentUser', {}, signal), gcTime: 0 })
  const linked = useQuery({
    queryKey: ['linkedIdentities', session.data?.id, session.data?.authority_revision],
    queryFn: ({ signal }) => api('linkedIdentities', {}, signal),
    enabled: session.isSuccess,
    gcTime: 0,
  })
  if (session.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (!session.data) return <Link to="/login">{t('back')}</Link>
  return (
    <section className="panel mx-auto grid max-w-lg grid-cols-1 gap-5 [overflow-wrap:anywhere]">
      <h1 className="page-title">{session.data.display_name}</h1>
      <nav className="flex flex-wrap gap-x-5 gap-y-2 text-action underline">
        <Link to="/dashboard">{t('dashboard')}</Link>
        <Link to="/keys">{t('keys')}</Link>
        <Link to="/profile">{t('profile')}</Link>
        <Link to="/purchase">{t('purchase')}</Link>
        {session.data.actions.includes('publish') && <Link to="/admin/accounts">{t('accounts')}</Link>}
        {session.data.actions.includes('audit') && <Link to="/admin/ops">{t('ops')}</Link>}
        {session.data.actions.includes('audit') && <Link to="/admin/audit">{t('audit')}</Link>}
      </nav>
      <Organization />
      {linked.isPending && <p role="status">{t('loading', { ns: 'app' })}</p>}
      {linked.isError && <Notice kind="danger" title={t('unavailable', { ns: 'app' })} />}
      {linked.isSuccess && <External purpose="bind" linked={linked.data} />}
    </section>
  )
}
