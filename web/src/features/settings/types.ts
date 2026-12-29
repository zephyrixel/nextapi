import type { Schema } from '../../api/http'
import type { FieldGroup, RevisionConflict } from '../../shared/forms'

export type SettingSections = {
  site: { title: string; documentation: string; menus: string[]; legalRevision: string }
  identity: { registration: boolean; providers: string[]; challenges: string[]; defaults: string[] }
  mail: { configured: boolean; language: string; templates: string[] }
  gateway: { operations: string[]; concurrency: number; moderation: string; destinations: string[] }
  billing: { priceSources: string[]; plans: string[]; noticeThreshold: Schema['Money'] }
  operations: { retentionDays: number; alerts: string[]; storagePurposes: string[]; backupEnabled: boolean }
}

export interface SectionSpec<S extends Schema['Section']> {
  section: S
  readAction: string
  writeAction: string
  revision: string
  groups: FieldGroup<SettingSections[S]>[]
  project(draft: SettingSections[S]): Schema['SettingsPatch']
  conflict?: RevisionConflict<Schema['SettingsView'], SettingSections[S]>
}
