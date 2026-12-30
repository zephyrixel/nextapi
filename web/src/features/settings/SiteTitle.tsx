import { useTranslation } from 'react-i18next'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function SiteTitle({ value, change }: { value: string | null; change: (title: string | null) => void }) {
  const { t } = useTranslation('settings')
  return <div className="grid max-w-xl gap-3">
    <Field label={t('siteTitle')} control={<Input name="title" value={value ?? ''} disabled={value === null}
      required={value !== null} onChange={event => change(event.target.value)} />} />
    <label className="flex min-h-touch items-center gap-2">
      <input type="checkbox" checked={value === null} onChange={e => change(e.target.checked ? null : '')} />
      {t('restoreDefault')}
    </label>
  </div>
}
