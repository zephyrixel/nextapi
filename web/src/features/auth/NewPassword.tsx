import { useTranslation } from 'react-i18next'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function NewPassword() {
  const { t } = useTranslation('auth')
  return <Field label={t('newPassword')} hint={t('length')} control={
    <Input type="password" name="password" autoComplete="new-password" required maxLength={256}
      onInput={event => {
        const bytes = new TextEncoder().encode(event.currentTarget.value).length
        event.currentTarget.setCustomValidity(bytes < 12 || bytes > 256 ? t('length') : '')
      }} />
  } />
}
