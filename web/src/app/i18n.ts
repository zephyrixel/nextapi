import { createInstance, type BackendModule } from 'i18next'
import { initReactI18next } from 'react-i18next'
import en from '../locales/en/app.json'
import zh from '../locales/zh/app.json'

const resources = import.meta.glob<Record<string, string>>(
  ['../locales/*/*.json', '!../locales/*/app.json'],
  { import: 'default' },
)

const featureLocales: BackendModule = {
  type: 'backend',
  init() {},
  read(language, namespace, done) {
    const load = resources[`../locales/${language}/${namespace}.json`]
    if (!load) {
      done(new Error('Missing locale resource'), false)
      return
    }
    void load().then(data => done(null, data), error => done(error, false))
  },
}

export const i18n = createInstance()
export const ready = i18n.use(featureLocales).use(initReactI18next).init({
  lng: new URLSearchParams(location.search).get("lang") === "en" ? "en" : "zh",
  fallbackLng: 'en',
  supportedLngs: ['zh', 'en'],
  partialBundledLanguages: true,
  ns: ['app'],
  defaultNS: 'app',
  resources: { en: { app: en }, zh: { app: zh } },
})
