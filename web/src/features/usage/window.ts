import type { Params } from '@/api/http'

export type CallFilters = Omit<NonNullable<Params<'listUsage'>['query']>, 'cursor'>
// The GET filter is applied before running and waiting are both projected as held.
export const statuses = ['running', 'waiting', 'review', 'settled', 'released']

const day = 86_400_000

export function weekEnding(asOf: string) {
  const today = Date.parse(asOf.slice(0, 10))
  const days = Array.from({ length: 7 }, (_, i) => new Date(today - (6 - i) * day).toISOString().slice(0, 10))
  return { days, from: days[0] + 'T00:00:00.000Z', to: asOf }
}

// Only business filters can travel in a link. A cursor belongs to a single query.
export function callFilters(params: URLSearchParams): CallFilters {
  const filters: CallFilters = {}
  for (const field of ['from', 'to'] as const) {
    const date = params.get(field)
    if (date && /^\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d{1,6}0*)?)?(Z|[+-]\d\d:\d\d)$/.test(date)
      && Number.isFinite(Date.parse(date))) filters[field] = date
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
