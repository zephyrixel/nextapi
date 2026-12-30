import { createInstance, type BackendModule } from 'i18next'
import { initReactI18next } from 'react-i18next'
import { initialPreferences } from '@/shared/theme/preferences'

const resources = import.meta.glob<Record<string, unknown>>('../locales/*/*.json', { import: 'default' })

const locales: BackendModule = {
  type: 'backend',
  init() {},
  read(language, namespace, done) {
    const load = resources[`../locales/${language}/${namespace}.json`]
    if (!load) {
      done(new Error('Missing locale resource'), false)
      return
    }
    // Login shares its copy with the rest of auth, without fetching the full catalog at sign-in.
    const login = namespace === 'auth' && resources[`../locales/${language}/login.json`]
    const catalog = login ? Promise.all([login(), load()]).then(([shared, page]) => ({ ...shared, ...page })) : load()
    void catalog.then(data => done(null, data), error => done(error, false))
  },
}

export const i18n = createInstance()
export const ready = i18n.use(locales).use(initReactI18next).init({
  lng: initialPreferences.language,
  // Both catalogs have the same keys. Fetch only the selected locale on entry.
  fallbackLng: false,
  supportedLngs: ['zh', 'en'],
  ns: ['app'],
  defaultNS: 'app',
})
