import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation } from 'react-router'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Notice } from '@/shared/ui/Notice'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { decide, preview } from './mcp'

export function Authorize() {
  const { key, search } = useLocation()
  return <Consent key={key} navigation={key} search={search} />
}

function Consent({ navigation, search }: { navigation: string; search: string }) {
  const { t } = useTranslation('auth')
  const [selected, setSelected] = useState<string[]>([])
  const consent = useQuery({
    queryKey: ['mcpConsent', navigation], retry: false, gcTime: 0, refetchOnWindowFocus: false,
    queryFn: ({ signal }) => preview(search, signal),
  })
  const sensitive = consent.data?.tools.some(tool => selected.includes(tool.name) && tool.sensitive)
  const decision = useMutation({
    mutationFn: async (form: FormData | null) => {
      if (!consent.isSuccess) throw new Error('unavailable')
      return decide(search, consent.data.redirect, form ? selected : [], form && sensitive ? form : undefined)
    },
    onSuccess: url => location.replace(url),
    retry: false, gcTime: 0,
  })
  const busy = decision.isPending || decision.isSuccess
  return <section className="panel mx-auto grid max-w-2xl gap-4">
    <h1 className="page-title">{t('mcpApprove')}</h1>
    <RequestStatus state={consent} />
    {consent.isError && (consent.error.message === '401' ? <>
      <a href="/login" target="_blank" rel="noreferrer">{t('signIn')}</a>
      <Button label={t('afterLogin')} intent="primary" onClick={() => void consent.refetch()} />
    </> : <Button label={t('retry')} intent="secondary" onClick={() => void consent.refetch()} />)}
    {consent.isSuccess && <form className="grid min-w-0 gap-4" onSubmit={event => {
      event.preventDefault()
      if (selected.length && !busy) decision.mutate(new FormData(event.currentTarget))
    }}>
      <h2 className="text-lg font-semibold"><bdi>{consent.data.client}</bdi></h2>
      <p>{t('returnTo')} · <bdi>{consent.data.redirect}</bdi></p>
      <fieldset className="grid min-w-0 gap-3" disabled={busy}>
        <legend className="mb-2 font-medium">{t('scopes')}</legend>
        <p>{t('chooseTools')}</p>
        {consent.data.tools.map(tool => <label className="flex min-h-touch items-start gap-3 border-t pt-3" key={tool.name}>
          <input type="checkbox" checked={selected.includes(tool.name)}
            onChange={event => setSelected(event.target.checked ? [...selected, tool.name] : selected.filter(n => n !== tool.name))} />
          <span className="min-w-0">
            <strong>{tool.name}</strong> · {t(tool.readOnly ? 'readOnly' : 'writeAccess')}
            {tool.sensitive && <span className="text-warning"> · {t('sensitive')}</span>}
            <span className="block text-sm text-muted-foreground">{tool.description}</span>
          </span>
        </label>)}
        {sensitive && <>
          <Field label={t('password')} control={<Input type="password" name="password" autoComplete="current-password" required />} />
          <Field label={t('otp')} control={<Input name="otp" autoComplete="one-time-code" inputMode="numeric" />} />
        </>}
      </fieldset>
      {decision.isError && <Notice kind="danger" title={t('uncertain')} />}
      <div className="flex flex-wrap gap-3">
        <Button intent="primary" type="submit" label={t('allowSelected')} disabled={busy || !selected.length} busy={decision.isPending && !!decision.variables} />
        <Button intent="secondary" label={t('denyAccess')} disabled={busy} busy={decision.isPending && !decision.variables} onClick={() => decision.mutate(null)} />
      </div>
    </form>}
  </section>
}
