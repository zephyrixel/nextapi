import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'
import { access } from './access'

interface Connections {
  endpoint: string
  connections: { id: string; name: string; redirect_uri: string; scopes: string[]; expires_at: string }[]
}
interface Tool {
  name: string
  description: string
  annotations: { readOnlyHint: boolean }
}
interface Consent { client: string; redirect_uri: string; tools: Tool[] }

export function Delegations() {
  const { t } = useTranslation('auth')
  const grants = useQuery({ queryKey: ['mcp'], queryFn: () => access<Connections>('me/mcp'), gcTime: 0 })
  const revoke = useMutation({
    mutationFn: (id: string) => access('me/mcp/' + id, 'DELETE'),
    onSuccess: () => grants.refetch(),
  })
  return <section className="panel mx-auto grid max-w-2xl gap-5 [overflow-wrap:anywhere]">
    <h1 className="page-title">{t('mcp')}</h1>
    <p>{t('mcpHelp')}</p>
    <code>{grants.data?.endpoint}</code>
    {grants.data?.connections.length === 0 && <p>{t('noConnections')}</p>}
    {grants.data?.connections.map(g => <article className="grid gap-2 border-t border-control pt-4" key={g.id}>
      <h2 className="font-semibold">{g.name}</h2>
      <p>{g.redirect_uri}</p>
      <p>{g.scopes.join(', ')}</p>
      <time dateTime={g.expires_at}>{t('until')} {new Date(g.expires_at).toLocaleString()}</time>
      <Button intent="danger" busy={revoke.isPending} label={t('revokeConnection')} onClick={() => revoke.mutate(g.id)} />
    </article>)}
    {(grants.isError || revoke.isError) && <Notice kind="danger" title={t('failed')} />}
    <Link className="text-action underline" to="/security">{t('security')}</Link>
  </section>
}

function requestParams() {
  // In particular, never copy approval or password fields out of the URL.
  const params = new URLSearchParams(location.search)
  const body: Record<string, string> = {}
  for (const field of ['client_id', 'redirect_uri', 'response_type', 'code_challenge', 'code_challenge_method', 'resource', 'scope', 'state']) {
    const values = params.getAll(field)
    if (values.length > 1) throw new Error('duplicate')
    if (values[0] !== undefined) body[field] = values[0]
  }
  return body
}

export function Authorize() {
  const { t } = useTranslation('auth')
  const [selected, setSelected] = useState<string[]>([])
  const consent = useQuery({
    queryKey: ['mcpConsent'], retry: false, gcTime: 0, refetchOnWindowFocus: false,
    queryFn: () => access<Consent>('me/mcp/consent', 'POST', requestParams()),
  })
  const sensitive = consent.data?.tools.some(tool => selected.includes(tool.name) &&
    (!tool.annotations.readOnlyHint || tool.name.startsWith('admin_')))
  const decision = useMutation({
    mutationFn: async (form: FormData | null) => {
      const body = { ...requestParams(), approved: form ? selected : [], ...(form && sensitive ? { password: form.get('password') } : {}) }
      const result = await access<{ location: string }>('me/mcp/consent', 'POST', body, String(form?.get('otp') ?? ''))
      location.replace(result.location)
    },
    retry: false, gcTime: 0,
  })
  if (consent.isPending) return <p role="status">{t('loading', { ns: 'app' })}</p>
  if (!consent.data) return <section className="panel mx-auto grid max-w-lg gap-4">
    {consent.error?.message === '401' ? <>
      <a href="/login" className="text-action underline" target="_blank" rel="noreferrer">{t('signIn')}</a>
      <Button label={t('afterLogin')} intent="primary" onClick={() => void consent.refetch()} />
    </> : <Notice kind="danger" title={t('failed')} />}
  </section>
  return <form className="panel mx-auto grid max-w-2xl gap-4 [overflow-wrap:anywhere]" onSubmit={e => {
    e.preventDefault()
    if (selected.length) decision.mutate(new FormData(e.currentTarget))
  }}>
    <h1 className="page-title">{t('mcpApprove')}</h1>
    <h2 className="font-semibold"><bdi>{consent.data.client}</bdi></h2>
    <p>{t('returnTo')} <bdi>{consent.data.redirect_uri}</bdi></p>
    <p>{t('chooseTools')}</p>
    {consent.data.tools.map(tool => <label className="flex items-start gap-3" key={tool.name}>
      <input type="checkbox" checked={selected.includes(tool.name)}
        onChange={e => setSelected(e.target.checked ? [...selected, tool.name] : selected.filter(n => n !== tool.name))} />
      <span><strong>{tool.name}</strong> · {t(tool.annotations.readOnlyHint ? 'readOnly' : 'writeAccess')}
        <span className="block text-sm text-secondary">{tool.description}</span>
      </span>
    </label>)}
    {sensitive && <>
      <label>{t('password')}<input className="control" type="password" name="password" required autoComplete="current-password" /></label>
      <label>{t('otp')}<input className="control" name="otp" autoComplete="one-time-code" inputMode="numeric" /></label>
    </>}
    {decision.isError && <Notice kind="danger" title={t('failed')} />}
    <div className="flex flex-wrap gap-3">
      <Button intent="primary" type="submit" label={t('allowSelected')} disabled={!selected.length} busy={decision.isPending} />
      <Button intent="secondary" label={t('denyAccess')} disabled={decision.isPending} onClick={() => decision.mutate(null)} />
    </div>
  </form>
}
