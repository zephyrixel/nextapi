import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { useRead } from '@/api/useRead'

export function useLoginTerms() {
  const content = useRead('publicContent', {})
  const [accepted, setAccepted] = useState<string | null>(null)
  const revision = content.data?.login_revision
  const terms = content.data?.login_terms
  useEffect(() => setAccepted(null), [revision])
  return {
    failed: content.isError,
    adminOnly: content.data?.admin_only,
    allowed: content.isSuccess && (!terms || (!!revision && accepted === revision)),
    terms, revision, accept: setAccepted,
    reload: content.refetch,
  }
}

export function Legal({ consent }: { consent: ReturnType<typeof useLoginTerms> }) {
  const { t } = useTranslation('login')
  if (consent.failed) return <div className="grid gap-2">
    <p className="text-sm text-warning" role="alert">{t('loginTermsUnavailable')}</p>
    <Button label={t('retry')} intent="secondary" onClick={() => void consent.reload()} />
  </div>
  if (!consent.terms) return null
  return <div className="grid gap-2">
    <div role="region" aria-label={t('terms')} tabIndex={0}
      className="max-h-48 overflow-auto rounded-control bg-muted p-3 text-sm whitespace-pre-wrap">
      {consent.terms}
    </div>
    <label className="flex min-h-touch items-center gap-2">
      <input required name="terms_revision" type="checkbox" value={consent.revision ?? ''}
        checked={consent.allowed} onChange={e => consent.accept(e.target.checked ? e.target.value : null)} />
      {t('accept')}
    </label>
  </div>
}
