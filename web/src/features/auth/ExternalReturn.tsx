import { useQuery } from '@tanstack/react-query'
import { useLayoutEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate } from 'react-router'
import { api, type Schema } from '@/api/http'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { LoginStep, UnsupportedStep } from './VerifySignIn'

// Only the factor callback is continued by an HttpOnly pending cookie.
// Other session information must come from the server, never from the URL.
function callbackStep(search: string): Schema['SessionResult'] | 'unavailable' | undefined {
  const params = new URLSearchParams(search)
  if (params.has('error') || params.getAll('step').length > 1) return 'unavailable'
  switch (params.get('step')) {
    case 'challenge': return { step: 'challenge', flow_id: 'external' }
    case 'verify': {
      const flow = params.get('flow_id')
      return flow && flow.length === 64 ? { step: 'verify', flow_id: flow } : 'unavailable'
    }
    case 'authenticated':
    case null: return undefined
    default: return 'unavailable'
  }
}

function useCleanCallback() {
  const { pathname, search, hash } = useLocation()
  const navigate = useNavigate()
  const [step] = useState(() => callbackStep(search))
  useLayoutEffect(() => {
    if (search || hash) void navigate(pathname, { replace: true })
  }, [pathname, search, hash, navigate])
  return step
}

export function ExternalReturn() {
  const step = useCleanCallback()
  if (step === 'unavailable') return <UnsupportedStep />
  if (step) return <LoginStep step={step} back={() => location.replace('/login')} />
  return <SignedIn />
}

export function BindDecision() {
  const { t } = useTranslation('auth')
  useCleanCallback()
  const user = useRead('currentUser', {})
  if (user.isPending) return <RequestStatus state={user} />
  if (!user.isSuccess) return <UnsupportedStep />
  return <section className="panel mx-auto grid max-w-md gap-4">
    <h1 className="page-title">{t('bindTitle')}</h1>
    <p>{t('bindInfo', { name: user.data.display_name })}</p>
    <div className="flex flex-wrap items-center gap-3">
      <Link to="/profile" className="primary-link" replace>{t('profile')}</Link>
      <Link to="/dashboard" replace>{t('cancel')}</Link>
    </div>
  </section>
}

function SignedIn() {
  const { t } = useTranslation('auth')
  const session = useRead('currentUser', {})
  const linked = useQuery({
    queryKey: ['linkedIdentities', session.data?.id, session.data?.authority_revision],
    queryFn: ({ signal }) => api('linkedIdentities', {}, signal),
    enabled: session.isSuccess, gcTime: 0,
  })
  if (session.isPending) return <p role="status">{t('checking')}</p>
  if (!session.isSuccess) return <UnsupportedStep />
  const user = session.data
  return <section className="panel mx-auto grid max-w-lg gap-4">
    <p role="status" className="text-success">{t('signedIn')}</p>
    <h1 className="page-title">{user.display_name}</h1>
    <RequestStatus state={linked} />
    {linked.isError && <Button label={t('retry')} intent="secondary" onClick={() => void linked.refetch()} />}
    {linked.isSuccess && linked.data.map(name => <p key={name}>{t('linked', { name })}</p>)}
    <nav className="flex flex-wrap items-center gap-4">
      <Link className="primary-link" to="/dashboard" replace>{t('dashboard')}</Link>
      <Link to="/profile" replace>{t('profile')}</Link>
      <Link to="/keys" replace>{t('keys')}</Link>
      <Link to="/purchase" replace>{t('purchase')}</Link>
      {user.actions.includes('publish') && <Link to="/admin/accounts" replace>{t('accounts')}</Link>}
      {user.actions.includes('audit') && <Link to="/admin/ops" replace>{t('ops')}</Link>}
      {user.actions.includes('audit') && <Link to="/admin/audit" replace>{t('audit')}</Link>}
    </nav>
  </section>
}
