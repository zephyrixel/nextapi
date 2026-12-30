import { useQuery } from '@tanstack/react-query'
import { ArrowLeft } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, NavLink, useLocation } from 'react-router'
import { api } from '@/api/http'
import { RouteLoading } from './boundaries'
import { Brand, PageContent, usePage } from './layouts'
import { MobileNavigation } from './MobileNavigation'
import { PreferenceControls } from './Preferences'
import { page, publicPages, userPages } from './route-table'

const links = publicPages.filter(route => route.handle.group === 'public')

export function Component() {
  const { t } = useTranslation()
  const { state } = useLocation()
  const current = usePage()
  // Share the homepage and Legal queries without starting a second request.
  const content = useQuery({
    queryKey: current?.id === 'site' ? ['publicContent'] : ['publicContent', {}],
    queryFn: ({ signal }) => api('publicContent', {}, signal),
  })
  const site = useQuery({
    queryKey: ['publicSite'],
    queryFn: ({ signal }) => api('publicSite', {}, signal),
  })
  const adminOnly = content.data?.admin_only
  const showPublic = !adminOnly && !content.isPending
  const registration = showPublic && site.data?.registration_open
  const from = current?.id === 'models' && userPages.find(route =>
    route.handle.group && route.id === state?.fromWorkspace,
  )
  const navigation = (
    <nav aria-label={t('navigation')} className="flex flex-col gap-1 lg:flex-row">
      {links.map(route => (
        <NavLink key={route.id} className="nav-link" to={route.path} end>{t(route.handle.titleKey)}</NavLink>
      ))}
      {registration && current?.id !== 'register' && current?.id !== 'login' && (
        <Link className="nav-link sm:hidden" to={page('register').path}>{t('pages.register')}</Link>
      )}
    </nav>
  )
  const registering = current?.handle.visibility === 'registration'
  const published = current?.handle.group === 'public' || current?.id === 'batchDocs' || registering
  if (published && (content.isPending || (registering && site.isPending))) return <RouteLoading />
  if ((published && adminOnly) || (registering && site.data?.registration_open === false)) {
    return <Navigate replace to="/login" />
  }
  return (
    <>
      <header className="app-header">
        <div className="header-inner gap-x-0 max-sm:px-1">
          <div className="flex items-center gap-1 lg:gap-5">
            {showPublic && <MobileNavigation className="lg:hidden">{navigation}</MobileNavigation>}
            <Brand compact />
            {showPublic && <div className="hidden lg:block">{navigation}</div>}
          </div>
          <div className="flex items-center gap-1 text-sm">
            <PreferenceControls withDensity />
            {current?.id !== 'login' && <Link className="nav-link" to="/login">{t('pages.login')}</Link>}
            {registration && current?.id !== 'register' && (
              <Link className={current?.id === 'login' ? 'primary-link' : 'primary-link max-sm:hidden'} to={page('register').path}>{t('pages.register')}</Link>
            )}
          </div>
        </div>
      </header>
      <PageContent>
        {from && (
          <Link to={from.path} className="inline-flex min-h-touch w-fit items-center gap-2 text-sm">
            <ArrowLeft aria-hidden="true" className="size-4" />{t('backToWorkspace')}
          </Link>
        )}
      </PageContent>
    </>
  )
}
