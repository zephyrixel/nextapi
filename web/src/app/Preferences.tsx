import { AlignJustify, Monitor, Moon, Sun } from 'lucide-react'
import { createContext, useContext, useLayoutEffect, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { applyTheme, initialPreferences, remember } from '@/shared/theme/preferences'
import type { Density, Theme } from '@/shared/theme/types'

interface Appearance {
  theme: Theme
  density: Density
  setTheme: (theme: Theme) => void
  setDensity: (density: Density) => void
}

const Preferences = createContext<Appearance | null>(null)

export function PreferencesBoundary({ children }: { children: ReactNode }) {
  const { i18n } = useTranslation()
  const [theme, setTheme] = useState(initialPreferences.theme)
  const [density, setDensity] = useState(initialPreferences.density)
  useLayoutEffect(() => applyTheme(theme), [theme])
  useLayoutEffect(() => {
    document.documentElement.dataset.density = density
  }, [density])
  useLayoutEffect(() => {
    document.documentElement.lang = i18n.language === 'en' ? 'en' : 'zh-CN'
  }, [i18n.language])

  return <Preferences.Provider value={{ theme, density, setTheme, setDensity }}>{children}</Preferences.Provider>
}

const icons = { light: Sun, dark: Moon, system: Monitor }

export function PreferenceControls({ withDensity = false }: { withDensity?: boolean }) {
  const { t, i18n } = useTranslation()
  const preferences = useContext(Preferences)
  if (!preferences) throw new Error('Missing PreferencesBoundary')
  const { theme, density, setTheme, setDensity } = preferences
  const Icon = icons[theme]
  const nextLanguage = i18n.language === 'en' ? 'zh' : 'en'

  return (
    <div className="flex shrink-0 items-center">
      {withDensity && (
        <button
          className="tool-button pointer-coarse:hidden"
          title={t('density')}
          aria-label={t('compact')}
          aria-pressed={density === 'compact'}
          onClick={() => {
            const next = density === 'compact' ? 'standard' : 'compact'
            setDensity(next)
            remember('density', next)
          }}
        >
          <AlignJustify aria-hidden="true" />
        </button>
      )}
      <label className="tool-button relative has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring" title={t('appearance')}>
        <Icon aria-hidden="true" />
        <select
          className="absolute inset-0 size-full cursor-pointer opacity-0"
          aria-label={t('appearance')}
          value={theme}
          onChange={event => {
            const next = event.target.value
            if (next === 'light' || next === 'dark' || next === 'system') {
              setTheme(next)
              remember('theme', next)
            }
          }}
        >
          <option value="system">{t('system')}</option>
          <option value="light">{t('light')}</option>
          <option value="dark">{t('dark')}</option>
        </select>
      </label>
      <button
        className="tool-button text-sm font-medium"
        lang={nextLanguage}
        aria-label={nextLanguage === 'en' ? 'EN · English' : '中文'}
        title={t('language')}
        onClick={() => {
          remember('language', nextLanguage)
          void i18n.changeLanguage(nextLanguage)
        }}
      >
        {nextLanguage === 'en' ? 'EN' : '中'}
      </button>
    </div>
  )
}
