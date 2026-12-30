import type { Density, Language, Theme } from './types'

type Values = { theme: Theme; density: Density; language: Language }

function stored(key: keyof Values) {
  try {
    return localStorage.getItem(`nextapi.${key}`)
  } catch {
    return null
  }
}

export function remember<K extends keyof Values>(key: K, value: Values[K]) {
  try {
    localStorage.setItem(`nextapi.${key}`, value)
  } catch {
    // Storage can be disabled. The current document still owns its preferences.
  }
}

const appearance = document.documentElement.dataset.appearance
const language = new URLSearchParams(location.search).get('lang')

export const initialPreferences: Values = {
  theme: appearance === 'light' || appearance === 'dark' ? appearance : 'system',
  density: stored('density') === 'compact' ? 'compact' : 'standard',
  language: language === 'en' || language === 'zh' ? language : stored('language') === 'en' ? 'en' : 'zh',
}

export function applyTheme(theme: Theme) {
  const root = document.documentElement
  const system = matchMedia('(prefers-color-scheme: dark)')
  const update = () => {
    const color = theme === 'system' ? (system.matches ? 'dark' : 'light') : theme
    root.dataset.appearance = theme
    root.dataset.theme = color
    root.style.colorScheme = color
  }
  update()
  if (theme !== 'system') return
  system.addEventListener('change', update)
  return () => system.removeEventListener('change', update)
}
