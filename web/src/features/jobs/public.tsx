import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

export function BatchGuide() {
  const { t } = useTranslation('jobs')
  return <section className="panel mx-auto grid max-w-xl gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <p>{t('billing')}</p>
    <p>{t('guide')}</p>
    <Link className="text-action underline" to="/jobs/new">{t('new')}</Link>
  </section>
}
