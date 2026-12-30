import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

export function BatchGuide() {
  const { t } = useTranslation('jobs')
  return <article className="panel mx-auto grid max-w-2xl gap-5">
    <h1 className="page-title">{t('guideTitle')}</h1>
    <p className="text-muted-foreground">{t('conditions')}</p>
    <ol className="grid list-decimal gap-4 pl-5 marker:text-muted-foreground">
      {(['choose', 'describe', 'collect'] as const).map(step => <li key={step} className="pl-2">
        <h2 className="text-lg font-semibold">{t(step)}</h2>
        <p>{t(step + 'Help')}</p>
      </li>)}
    </ol>
    <p className="border-t pt-4 text-sm text-muted-foreground">{t('billing')}</p>
    <nav className="flex flex-wrap items-center gap-4">
      <Link className="primary-link" to="/jobs/new">{t('new')}</Link>
      <Link to="/jobs">{t('title')}</Link>
    </nav>
  </article>
}
