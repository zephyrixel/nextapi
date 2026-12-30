import { useMutation, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'
import { access } from './access'
import { VerifySignIn } from './VerifySignIn'

interface Flow { flow: string; options: { publicKey: object } }
interface Device { id: string; name: string; rp: string; matches_site: boolean; used_at: string | null }
interface SignedIn { step: 'authenticated' | 'challenge'; flow_id: string }

// Use the browser's standard WebAuthn JSON conversion for binary fields and extensions.
const webauthn = globalThis.PublicKeyCredential as unknown as {
  parseCreationOptionsFromJSON?: (value: object) => PublicKeyCredentialCreationOptions
  parseRequestOptionsFromJSON?: (value: object) => PublicKeyCredentialRequestOptions
}

export function PasskeyLogin() {
  const { t } = useTranslation('auth')
  const signIn = useMutation({
    mutationFn: async (form: HTMLFormElement) => {
      const data = new FormData(form)
      const { flow, options } = await access<Flow>('passkeys/login', 'POST', {
        name: data.get('name'), terms_revision: data.get('terms_revision'),
      })
      if (!webauthn?.parseRequestOptionsFromJSON) throw new Error("unsupported")
      const credential = await navigator.credentials.get({ publicKey: webauthn.parseRequestOptionsFromJSON(options.publicKey) })
      if (!credential) throw new Error('cancelled')
      return access<SignedIn>('passkeys/finish', 'POST', { flow, credential })
    },
    onSuccess: result => { if (result.step === 'authenticated') location.assign('/auth/callback') },
    retry: false, gcTime: 0,
  })
  if (!webauthn?.parseRequestOptionsFromJSON) return null
  if (signIn.data?.step === 'challenge') return <VerifySignIn otp flow={signIn.data.flow_id} back={signIn.reset} />
  return <>
    <Button form="sign-in" label={t('passkeyLogin')} intent="secondary" busy={signIn.isPending} onClick={e => {
      const form = e.currentTarget.form
      if (form && Array.from(form.querySelectorAll<HTMLInputElement>('input:not([type=password])')).every(i => i.reportValidity())) {
        signIn.mutate(form)
      }
    }} />
    {signIn.isError && <Notice kind="danger" title={t('failed')} />}
  </>
}

export function Passkeys() {
  const { t } = useTranslation('auth')
  const list = useQuery({ queryKey: ['passkeys'], queryFn: () => access<Device[]>('me/passkeys'), gcTime: 0 })
  const change = useMutation({
    mutationFn: async ({ form, id, remove }: { form: FormData; id?: string; remove?: boolean }) => {
      const otp = String(form.get('otp') ?? '')
      const name = form.get('name')
      if (id) return access('me/passkeys/' + id, remove ? 'DELETE' : 'PUT', remove ? undefined : name, otp)
      const { flow, options } = await access<Flow>('me/passkeys/register', 'POST', undefined, otp)
      if (!webauthn?.parseCreationOptionsFromJSON) throw new Error("unsupported")
      const credential = await navigator.credentials.create({ publicKey: webauthn.parseCreationOptionsFromJSON(options.publicKey) })
      if (!credential) throw new Error('cancelled')
      return access('me/passkeys/finish', 'POST', { flow, name, credential })
    },
    onSuccess: () => list.refetch(), retry: false, gcTime: 0,
  })
  return <section className="grid gap-3 border-t border-control pt-4">
    <h2 className="font-semibold">{t('passkeys')}</h2>
    {[...(list.data ?? []), ...(webauthn?.parseCreationOptionsFromJSON ? [null] : [])].map(device =>
      <form key={device?.id ?? 'new'} className="grid gap-2" onSubmit={event => {
        event.preventDefault()
        const form = event.currentTarget
        const remove = (event.nativeEvent as SubmitEvent).submitter?.getAttribute('value') === 'remove'
        change.mutate({ form: new FormData(form), ...(device ? { id: device.id } : {}), remove },
          { onSuccess: () => form.reset() })
      }}>
        {device && <p>{device.rp} · {device.matches_site ? t('thisSite') : t('otherSite')}
          {device.used_at && ' · ' + new Date(device.used_at).toLocaleString()}</p>}
        <label>{t('deviceName')}<input className="control" required name="name" maxLength={128} defaultValue={device?.name} /></label>
        <label>{t('otp')}<input className="control" name="otp" autoComplete="one-time-code" inputMode="numeric" /></label>
        <div className="flex gap-2">
          <Button type="submit" busy={change.isPending} intent="secondary" label={t(device ? 'renameDevice' : 'newDevice')} />
          {device && <Button type="submit" value="remove" formNoValidate disabled={change.isPending} intent="danger" label={t('removeItem')} />}
        </div>
      </form>)}
    {(change.isError || list.isError) && <Notice kind="danger" title={t('failed')} />}
  </section>
}
