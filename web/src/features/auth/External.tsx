import { useTranslation } from 'react-i18next'
import { useAuthorization, useIntegrations } from '@/api/integrations'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import { Legal, useLoginTerms } from './Legal'

type Props =
  | { purpose: 'login'; consent: ReturnType<typeof useLoginTerms> }
  | { purpose: 'register'; consent?: never }
  | { purpose: 'bind'; linked: string[]; consent?: never }

export function External(props: Props) {
  if (props.purpose === 'register') return <RegisterProviders />
  if (props.purpose === 'bind') return <Providers purpose="bind" linked={props.linked} />
  return <Providers purpose="login" consent={props.consent} />
}

function RegisterProviders() {
  const consent = useLoginTerms()
  if (consent.adminOnly) return null
  return <div className="grid gap-3 border-t pt-4">
    <Legal consent={consent} />
    <Providers purpose="register" consent={consent} />
  </div>
}

function Providers({ purpose, linked = [], consent }: {
  purpose: Props['purpose']; linked?: string[]; consent?: ReturnType<typeof useLoginTerms>
}) {
  const { t } = useTranslation('login')
  const options = useIntegrations()
  const start = useAuthorization()
  const providers = options.data?.providers.filter(p => !p.platform && !linked.includes(p.name)
    && (purpose !== 'register' || p.registration))
  return <>
    {providers?.map(({ name }) => <Button key={name} intent="secondary"
      disabled={start.isPending || (consent && !consent.allowed)} label={t(purpose, { name })}
      onClick={() => start.mutate({
        path: { provider: name },
        ...(purpose === 'bind' && { query: { return_to: '/profile' } }),
        body: purpose === 'bind' ? { purpose } : { purpose, ...(consent?.revision && { terms_revision: consent.revision }) },
      }, { onError: () => void consent?.reload() })} />)}
    {(start.isError || options.isError) && <Notice kind="danger" title={t('failed')} />}
  </>
}
