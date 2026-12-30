import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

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
