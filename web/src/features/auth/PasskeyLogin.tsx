import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'

export function PasskeyLogin({ onStep, disabled }: { onStep: (step: Schema['SessionResult']) => void; disabled: boolean }) {
  const { t } = useTranslation('login')
  const login = useMutation({
    mutationFn: async (fields: FormData) => (await import('./webauthn')).signIn(fields),
    retry: false, gcTime: 0,
    onSuccess: result => {
      if (result === 'authenticated') location.replace('/auth/callback')
      else onStep(result)
    },
  })
  if (typeof globalThis.PublicKeyCredential?.parseRequestOptionsFromJSON !== 'function') return null
  return <>
    <Button form="sign-in" label={t('passkeyLogin')} intent="secondary" disabled={disabled} busy={login.isPending}
      onClick={event => {
        const form = event.currentTarget.form
        const name = form?.elements.namedItem('name')
        if (form && name instanceof HTMLInputElement && name.reportValidity()) {
          const fields = new FormData(form)
          fields.delete('password')
          login.mutate(fields)
        }
      }} />
    {login.isError && <Notice kind="danger" title={t('failed')} />}
  </>
}
