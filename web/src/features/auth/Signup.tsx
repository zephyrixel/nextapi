import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useMutation } from '@tanstack/react-query'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

interface Turnstile {
  render(node: HTMLElement, options: { sitekey: string; action: string; size: string }): string
  remove(id: string): void
}
declare global { interface Window { turnstile?: Turnstile } }

function Challenge({ siteKey }: { siteKey: string }) {
  const { t } = useTranslation('auth')
  const root = useRef<HTMLDivElement>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    const script = document.createElement('script')
    let id: string | undefined
    const mount = () => {
      if (!root.current || !window.turnstile) return
      id = window.turnstile.render(root.current, { sitekey: siteKey, action: 'register', size: 'flexible' })
    }
    if (window.turnstile) mount()
    else {
      script.src = 'https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit'
      script.onload = mount
      script.onerror = () => setFailed(true)
      document.head.append(script)
    }
    return () => {
      script.onload = null
      script.onerror = null
      script.remove()
      if (id) window.turnstile?.remove(id)
    }
  }, [siteKey])
  return failed ? <p role="alert">{t('challengeFailed')}</p> : <div className="min-w-0" ref={root} />
}

export function Signup({ address, options, attempt }: { address: string; options: Schema['IntegrationOptions']; attempt: number }) {
  const { t } = useTranslation('auth')
  const promotion = useRef<HTMLInputElement>(null)
  const preview = useMutation({
    mutationFn: () => api('checkPromotion', { body: { address, code: promotion.current?.value.trim() ?? '' } }),
    gcTime: 0,
  })
  const reset = preview.reset
  useEffect(() => reset(), [address, reset])
  const invitation = useRef<HTMLInputElement>(null)
  const check = useMutation({
    mutationFn: () => api('checkInvitation', { body: { code: invitation.current?.value.trim() ?? '' } }),
    gcTime: 0,
  })
  return <>
    <Field label={t(options.invitation_required ? 'invitation' : 'optionalInvite')} control={
      <input className="control" ref={invitation} type="password" autoComplete="off" name="invitation"
        required={options.invitation_required} minLength={64} maxLength={64} onChange={() => check.reset()} />
    } />
    <Button label={t('checkInvite')} intent="secondary" busy={check.isPending} onClick={() => check.mutate()} />
    <RequestStatus state={check} />
    {check.data && <p role="status">{t('credit')} · {check.data.amount} {check.data.currency}</p>}
    <Field label={t('promotion')} control={<input className="control" ref={promotion} type="password"
      name="promotion" autoComplete="off" minLength={64} maxLength={64} onChange={() => preview.reset()} />} />
    <Button label={t('checkPromotion')} disabled={!address} intent="secondary" busy={preview.isPending} onClick={() => preview.mutate()} />
    <RequestStatus state={preview} />
    {preview.data && <p role="status">{t('credit')} · {preview.data.amount} {preview.data.currency}</p>}
    {options.registration_terms && <>
      <div className="max-h-52 overflow-auto whitespace-pre-wrap break-words text-sm">{options.registration_terms}</div>
      <label key={options.terms_revision}>
        <input type="checkbox" name="terms" value={options.terms_revision ?? ''} required /> {t('accept')}
      </label>
    </>}
    {options.turnstile_site_key && <Challenge key={attempt} siteKey={options.turnstile_site_key} />}
  </>
}
