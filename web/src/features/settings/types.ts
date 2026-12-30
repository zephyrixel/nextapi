import type { Schema } from '@/api/http'

export type SettingSection = Extract<Schema['Section'], 'site' | 'billing' | 'gateway'>
export const fields = { site: 'title', billing: 'orders_open', gateway: 'admission_open' } as const

export function settingValue(view: Schema['SettingsView'], section: SettingSection) {
  const field = view.fields.find(item => item.name === fields[section])
  if (view.section !== section || field?.kind !== 'value') return
  if (section === 'site' && typeof field.value === 'string') return field.value
  if (section !== 'site' && typeof field.value === 'boolean') return field.value
}
