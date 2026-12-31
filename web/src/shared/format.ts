// Report windows opt into UTC. Event times include the offset at the instant,
// which can differ from today's offset across a daylight-saving transition.
export function formatInstant(value: string | number | Date, locale: string, timeZone?: string) {
  const date = new Date(value)
  if (!Number.isFinite(date.getTime())) return '—'
  const options: Intl.DateTimeFormatOptions = {
    year: 'numeric', month: '2-digit', day: '2-digit',
    hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23',
  }
  if (timeZone === 'UTC') return date.toLocaleString(locale, { ...options, timeZone }) + ' UTC'
  return date.toLocaleString(locale, { ...options, timeZone, timeZoneName: 'shortOffset' })
}
