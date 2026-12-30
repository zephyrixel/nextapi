import { useTranslation } from 'react-i18next'
import { Link, useLoaderData, useParams, useSearchParams } from 'react-router'
import { Brand, PageContent, usePage } from './layouts'
import { PreferenceControls } from './Preferences'
import { loadMember, SessionBoundary } from './session'

export { loadMember as loader }

export function Component() {
  const member = useLoaderData<typeof loadMember>()
  const { t } = useTranslation()
  const current = usePage()
  const { id } = useParams()
  const [search] = useSearchParams()
  const order = current?.id === 'checkout' ? id : search.get('order_id')
  return (
    <SessionBoundary member={member}>
      <header className="app-header">
        <div className="header-inner max-w-3xl">
          <Brand compact />
          {order && /^[1-9]\d*$/.test(order) && (
            <span className="max-w-1/2 font-mono text-sm">{t('orderNumber', { id: order })}</span>
          )}
          <PreferenceControls />
        </div>
      </header>
      <PageContent className="max-w-3xl" />
      <footer className="mx-auto flex max-w-3xl flex-wrap items-start justify-between gap-3 px-4 text-sm md:px-5 xl:px-6">
        <Link className="inline-flex min-h-touch items-center underline" to="/purchase">{t('backToPurchase')}</Link>
        <details>
          <summary className="min-h-touch cursor-pointer py-3">{t('help')}</summary>
          <p className="max-w-sm text-muted-foreground">{t('checkoutHelp')}</p>
        </details>
      </footer>
    </SessionBoundary>
  )
}
