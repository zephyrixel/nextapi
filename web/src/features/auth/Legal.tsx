import { useTranslation } from 'react-i18next'
import { useRead } from '../../api/useRead'

export function Legal({ accept }: { accept?: (value: string | null) => void }) {
  const { t } = useTranslation('auth')
  const site = useRead('publicContent', {})
  if (!site.data?.login_terms) return null
  const { login_terms, login_revision } = site.data
  return <label className="grid gap-2" key={login_revision}>
    <span className="max-h-48 overflow-auto whitespace-pre-wrap break-words">{login_terms}</span>
    <span><input required name="terms_revision" type="checkbox" value={login_revision ?? ''}
      onChange={e => accept?.(e.target.checked ? e.target.value : null)} /> {t('accept')}</span>
  </label>
}
