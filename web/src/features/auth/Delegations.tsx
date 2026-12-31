import { useMutation, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link } from 'react-router'
import { Button } from '@/shared/ui/Button'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { access } from './access'
import { Confirm } from './Confirm'
import { connections } from './mcp'

export function Delegations() {
  const { t, i18n } = useTranslation('auth')
  const grants = useQuery({ queryKey: ['mcp'], queryFn: ({ signal }) => connections(signal), gcTime: 0 })
  const revoke = useMutation({
    mutationFn: (id: string) => access('me/mcp/' + encodeURIComponent(id), { method: 'DELETE' }),
    onSettled: () => grants.refetch(),
  })
  const purge = useMutation({
    mutationFn: () => access('me/mcp/revoked', { method: 'DELETE' }),
    onSettled: () => grants.refetch(),
  })
  return <section className="mx-auto grid max-w-3xl gap-4">
    <h1 className="page-title">{t('mcp')}</h1>
    <p className="text-muted-foreground">{t('mcpHelp')}</p>
    <RequestStatus state={grants} />
    {grants.isError && <Button intent="secondary" label={t('retry')} onClick={() => void grants.refetch()} />}
    {grants.isSuccess && <>
      <code className="select-all rounded-control bg-muted p-3">{grants.data.endpoint}</code>
      {grants.data.grants.length === 0 && <p>{t('noConnections')}</p>}
      {grants.data.grants.map(grant => <article className="panel grid justify-items-start gap-3" key={grant.id}>
        <h2 className="text-lg font-semibold"><bdi>{grant.name}</bdi></h2>
        <p>{t('returnTo')} · <bdi>{grant.redirect}</bdi></p>
        <p>{t('scopes')} · {grant.scopes}</p>
        <time dateTime={grant.expires}>{t('until')} {formatInstant(grant.expires, i18n.language)}</time>
        <Confirm label={t('revokeConnection')} description={t('revokePrompt', { name: grant.name })}
          busy={revoke.isPending || grants.isFetching} onConfirm={() => revoke.mutate(grant.id)} />
      </article>)}
    </>}
    <RequestStatus state={revoke} />
    <Confirm label={t('purgeRevoked')} description={t('purgeRevokedHelp')}
      busy={purge.isPending || grants.isFetching} onConfirm={() => purge.mutate()} />
    <RequestStatus state={purge} />
    {purge.isSuccess && <p role="status">{t('purgeDone')}</p>}
    <Link to="/security">{t('security')}</Link>
  </section>
}
