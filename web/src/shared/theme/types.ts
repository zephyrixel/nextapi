export type Theme = 'light' | 'dark' | 'system'
export type Density = 'standard' | 'compact'
export type Language = 'zh' | 'en'

export interface Preferences {
  theme: Theme
  density: Density
  language: Language
  pageSize: number
}
