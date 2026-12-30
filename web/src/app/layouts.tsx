import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Outlet, useLocation, useMatches, useNavigation } from 'react-router'
import { PreferencesBoundary } from './Preferences'
import { pageById } from './route-table'

export function usePage() {
  const matches = useMatches()
  const match = matches[matches.length - 1]
  return match && pageById.get(match.id)
}

export function RootLayout() {
  const { t } = useTranslation()
  const current = usePage()
  const { pathname } = useLocation()
  const previous = useRef(pathname)
  const navigation = useNavigation()
  const title = t(current?.handle.titleKey ?? 'notFound')

  useLayoutEffect(() => {
    document.title = `${title} · ${t('title')}`
  }, [title, t])

  useLayoutEffect(() => {
    if (previous.current === pathname) return
    previous.current = pathname
    window.scrollTo(0, 0)
    // Some pages mount a heading only after their first read. Stop waiting
    // once the user moves focus, or when the route changes again.
    const focusHeading = () => {
      const heading = document.querySelector('main h1')
      if (!(heading instanceof HTMLElement)) return false
      heading.tabIndex = -1
      heading.focus({ preventScroll: true })
      return true
    }
    if (focusHeading()) return
    const main = document.getElementById('main')
    main?.focus({ preventScroll: true })
    const observer = new MutationObserver(() => {
      const active = document.activeElement
      if ((active !== document.body && active !== main) || focusHeading()) observer.disconnect()
    })
    observer.observe(document.body, { childList: true, subtree: true })
    return () => observer.disconnect()
  }, [pathname])

  return (
    <PreferencesBoundary>
      <a className="skip-link" href="#main">{t('skip')}</a>
      {navigation.state === 'loading' && <span role="status" className="sr-only">{t('loading')}</span>}
      <Outlet />
    </PreferencesBoundary>
  )
}

export function Brand({ compact = false }: { compact?: boolean }) {
  const { t } = useTranslation()
  return (
    <Link to="/home" aria-label={t('title')} className="inline-flex min-h-touch shrink-0 items-center gap-2 rounded-control text-lg font-semibold tracking-tight">
      <svg aria-hidden="true" width="28" height="28" viewBox="0 0 28 28" fill="currentColor">
        <rect width="28" height="28" rx="8" />
        <path className="fill-primary-foreground" d="M6 21V7h3.5l9 9V7H22v14h-3.5l-9-9v9Z" />
      </svg>
      <span className={compact ? 'hidden sm:inline' : undefined}>{t('title')}</span>
    </Link>
  )
}

export function PageContent({ children, className = '' }: { children?: ReactNode; className?: string }) {
  const { t } = useTranslation()
  const current = usePage()
  return (
    <main id="main" tabIndex={-1} className={`page-grid ${className}`}>
      {children}
      {current?.handle.placeholder ? (
        <section className="space-y-3">
          <h1 className="page-title">{t(current.handle.titleKey)}</h1>
          <p className="text-muted-foreground">{t('unpublished')}</p>
        </section>
      ) : <Outlet />}
    </main>
  )
}
