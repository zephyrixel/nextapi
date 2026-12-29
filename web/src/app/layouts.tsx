import { Outlet } from 'react-router'
import { useTranslation } from 'react-i18next'

export function RootLayout() {
  const { t } = useTranslation()
  return (
    <main className="min-h-screen bg-canvas p-6 text-primary">
      <h1 className="text-2xl font-semibold">{t('title')}</h1>
      <Outlet />
    </main>
  )
}
