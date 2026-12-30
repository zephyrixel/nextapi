import type { Params } from '@/api/http'

export type CallFilters = Omit<NonNullable<Params<'listUsage'>['query']>, 'cursor'>
// The GET filter is applied before running and waiting are both projected as held.
export const statuses = ['running', 'waiting', 'review', 'settled', 'released']

const day = 86_400_000

// Workspace watermarks may include nanoseconds. The API and stored instants
// use microseconds, so round up to preserve membership in [from, to).
function usageBound(value: string) {
  const fraction = /\.\d{7,}/.exec(value)?.[0]
  if (!fraction) return value
  const micros = Number(fraction.slice(1, 7)) + (/[1-9]/.test(fraction.slice(7)) ? 1 : 0)
  if (micros === 1_000_000) return new Date(Date.parse(value) + 1).toISOString()
  return value.replace(fraction, '.' + String(micros).padStart(6, '0'))
}

export function weekEnding(asOf: string) {
  const today = Date.parse(asOf.slice(0, 10))
  const days = Array.from({ length: 7 }, (_, i) => new Date(today - (6 - i) * day).toISOString().slice(0, 10))
  return { days, from: days[0] + 'T00:00:00.000Z', to: usageBound(asOf) }
}

// Only business filters can travel in a link. A cursor belongs to a single query.
export function callFilters(params: URLSearchParams): CallFilters {
  const filters: CallFilters = {}
  for (const field of ['from', 'to'] as const) {
    const date = params.get(field)
    if (date && /^\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d+)?)?(Z|[+-]\d\d:\d\d)$/.test(date)
      && Number.isFinite(Date.parse(date))) filters[field] = usageBound(date)
  }
  const group = params.get('group_id')
  const model = params.get('model')?.trim()
  const status = params.get('status')
  const limit = Number(params.get('limit'))
  if (group && /^\d+$/.test(group)) filters.group_id = group
  if (model) filters.model = model
  if (status && statuses.includes(status)) filters.status = status
  if (Number.isInteger(limit) && limit >= 1 && limit <= 100) filters.limit = limit
  return filters
}

export function historyLink(filters: CallFilters, failures = false) {
  const query = new URLSearchParams()
  for (const [key, value] of Object.entries(filters)) query.set(key, String(value))
  if (failures) query.set('view', 'failures')
  return query.size ? '/usage?' + query : '/usage'
}
