import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { PageContent } from './layouts'

export function Component() {
  const { t } = useTranslation()
  return (
    <PageContent className="max-w-xl pt-12">
      <span className="text-lg font-semibold">{t('title')}</span>
      <section className="panel grid gap-4">
        <h1 className="page-title">{t('pages.setup')}</h1>
        <p className="text-muted-foreground">{t('setupGuide')}</p>
        <Link to="/login" className="w-fit">{t('backToLogin')}</Link>
      </section>
    </PageContent>
  )
}
