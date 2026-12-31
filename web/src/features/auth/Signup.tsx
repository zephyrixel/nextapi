import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useMutation } from '@tanstack/react-query'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '../../shared/ui/RequestStatus'

import { Challenge } from './Challenge'

interface Turnstile {
  render(node: HTMLElement, options: { sitekey: string; action: string; size: string }): string
  remove(id: string): void
}
declare global { interface Window { turnstile?: Turnstile } }

function TurnstileChallenge({ siteKey }: { siteKey: string }) {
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
  const [invalid, setInvalid] = useState('')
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
      <Input ref={invitation} type="password" autoComplete="off" name="invitation"
        required={options.invitation_required} minLength={64} maxLength={64} onChange={() => { check.reset(); setInvalid('') }} />
    } />
    <Button label={t('checkInvite')} intent="secondary" busy={check.isPending} onClick={() => {
      if (invitation.current?.value.trim().length === 64) check.mutate()
      else { setInvalid('invitation'); invitation.current?.focus() }
    }} />
    {invalid === 'invitation' && <p role="alert" className="text-sm text-destructive">{t('checkEntered')}</p>}
    <RequestStatus state={check} />
    {check.data && <p role="status">{t('credit')} · {check.data.amount} {check.data.currency}</p>}
    <Field label={t('promotion')} control={<Input ref={promotion} type="password"
      name="promotion" autoComplete="off" minLength={64} maxLength={64} onChange={() => { preview.reset(); setInvalid('') }} />} />
    <Button label={t('checkPromotion')} disabled={!address} intent="secondary" busy={preview.isPending} onClick={() => {
      if (promotion.current?.value.trim().length === 64) preview.mutate()
      else { setInvalid('promotion'); promotion.current?.focus() }
    }} />
    {invalid === 'promotion' && <p role="alert" className="text-sm text-destructive">{t('checkEntered')}</p>}
    <RequestStatus state={preview} />
    {preview.data && <p role="status">{t('credit')} · {preview.data.amount} {preview.data.currency}</p>}
    {options.registration_terms && <>
      <div role="region" aria-label={t('terms')} tabIndex={0} className="max-h-52 overflow-auto whitespace-pre-wrap break-words text-sm">{options.registration_terms}</div>
      <label className="flex min-h-touch items-center gap-2" key={options.terms_revision}>
        <input type="checkbox" name="terms" value={options.terms_revision ?? ''} required /> {t('accept')}
      </label>
    </>}
    {options.captcha && <Challenge key={attempt} widget={options.captcha} />}
    {options.turnstile_site_key && <TurnstileChallenge key={attempt} siteKey={options.turnstile_site_key} />}
  </>
}
