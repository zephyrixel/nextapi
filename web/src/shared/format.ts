export interface Formatters {
  money(value: string, currency: string, locale: string): string
  instant(value: string, timezone: string, locale: string): string
  quantity(value: string, unit: string, locale: string): string
}
