import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

// A previous build's lazy chunk may disappear while a form is open.
// Keep the notice outside the router so the user decides when to reload.
export function AssetRecovery() {
  const { t } = useTranslation()
  const [missing, setMissing] = useState(false)
  useEffect(() => {
    const notify = () => setMissing(true)
    window.addEventListener('vite:preloadError', notify)
    return () => window.removeEventListener('vite:preloadError', notify)
  }, [])
  if (!missing) return null
  return <div role="alert" className="flex flex-wrap items-center justify-center gap-3 border-b bg-card p-3">
    <span>{t('assetUnavailable')}</span>
    <button className="min-h-touch underline" type="button" onClick={() => window.location.reload()}>{t('reload')}</button>
  </div>
}

export function RouteLoading() {
  const { t } = useTranslation()
  return <p className="p-4 text-muted-foreground" role="status">{t('loading')}</p>
}

export function RouteError() {
  const { t } = useTranslation()
  return (
    <div className="mx-auto grid max-w-lg gap-4 p-4">
      <h1 className="page-title">{t('unavailable')}</h1>
      <Link to="/home">{t('backToHome')}</Link>
    </div>
  )
}

export function RootError() {
  return <main id="main" tabIndex={-1}><RouteError /></main>
}

export function NotFound() {
  const { t } = useTranslation()
  return (
    <main id="main" tabIndex={-1} className="mx-auto max-w-xl space-y-4 px-4 py-12">
      <h1 className="page-title">{t('notFound')}</h1>
      <Link to="/home">{t('backToHome')}</Link>
    </main>
  )
}
