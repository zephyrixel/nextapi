import { Outlet, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useEffect, useState } from 'react'

export function RootLayout() {
  const { t, i18n } = useTranslation()
  const [dark, setDark] = useState(() => matchMedia('(prefers-color-scheme: dark)').matches)
  const [compact, setCompact] = useState(false)
  const simulation = useLocation().pathname === '/simulation'
  const english = i18n.language === 'en'

  useEffect(() => {
    const root = document.documentElement
    root.lang = english ? 'en' : 'zh-CN'
    root.dataset.theme = dark ? 'dark' : 'light'
    root.dataset.density = compact ? 'compact' : 'standard'
  }, [english, dark, compact])

  return (
    <>
      <header className="border-b border-subtle bg-panel">
        <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-x-4 px-4 py-2 sm:px-8">
          <div className="flex items-center gap-2 font-semibold">
            <svg
              aria-hidden="true"
              width="27"
              height="27"
              viewBox="0 0 28 28"
              className="text-action"
              fill="currentColor"
            >
              <path d="M2 24V4h5l12 13V4h6v20h-5L8 11v13Z" />
            </svg>
            {t('title')}
            <span className="rounded-control bg-canvas px-2 py-1 text-xs font-medium text-secondary">
              {simulation ? t('simulation:title') : t('prototype')}
            </span>
          </div>
          <div className="flex flex-wrap text-sm text-secondary">
            <button className="min-h-touch px-2" aria-pressed={compact} onClick={() => setCompact(!compact)}>
              {t('compact')}
            </button>
            <button className="min-h-touch px-2" aria-pressed={dark} onClick={() => setDark(!dark)}>
              {t('dark')}
            </button>
            <button
              className="min-h-touch px-2"
              lang={english ? 'zh' : 'en'}
              onClick={() => void i18n.changeLanguage(english ? 'zh' : 'en')}
            >
              {english ? '中文' : 'English'}
            </button>
          </div>
        </div>
      </header>
      <main className="mx-auto max-w-6xl px-3 py-6 sm:px-8 sm:py-12">
        <Outlet />
      </main>
    </>
  )
}
