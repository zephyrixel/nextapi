import { SiteTitle } from './SiteTitle'
import { useTranslation } from 'react-i18next'
import { Stores } from './Stores'
import { Templates } from './Templates'

export function Settings() {
  const { t } = useTranslation('settings')
  return <div className="grid gap-4">
    <h1 className="page-title">{t('title')}</h1>
    <SiteTitle />
    <div className="grid min-w-0 items-start gap-4 lg:grid-cols-[3fr_2fr]">
      <Templates />
      <Stores />
    </div>
  </div>
}
