import { useTranslation } from 'react-i18next'

// SetupLayout already owns the title, introduction and return link.
export function Setup() {
  const { t } = useTranslation('auth')
  return <section className="grid gap-3">
    <h2 className="text-lg font-semibold">{t('deployment')}</h2>
    <ol className="grid list-decimal gap-2 pl-5">
      <li>{t('prepare')}</li>
      <li>{t('configure')}</li>
      <li>{t('verifyDeployment')}</li>
    </ol>
  </section>
}
