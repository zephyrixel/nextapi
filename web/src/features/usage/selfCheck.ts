// This endpoint belongs to the inference API and is absent from ControlApi.
interface Limit {
  period: string
  remaining: string
  ceiling: string
  held: string
  used: string
  ends_at: string | null
}

interface Snapshot {
  as_of: string
  since: string
  settled_calls: number
  amount: string
  currency: string
  group_rpm: number
  price_factor: string
  timezone: string
  limits: Limit[]
}

function isSnapshot(value: unknown): value is Snapshot {
  if (!value || typeof value !== 'object') return false
  const data: Record<string, unknown> = Object.fromEntries(Object.entries(value))
  return typeof data.as_of === 'string' && typeof data.since === 'string' && typeof data.timezone === 'string'
    && typeof data.settled_calls === 'number' && typeof data.group_rpm === 'number'
    && typeof data.amount === 'string' && typeof data.currency === 'string' && typeof data.price_factor === 'string'
    && Array.isArray(data.limits) && data.limits.every(row => row && typeof row.period === 'string'
      && typeof row.ceiling === 'string' && typeof row.remaining === 'string' && typeof row.held === 'string'
      && typeof row.used === 'string' && (row.ends_at === null || typeof row.ends_at === 'string'))
}

export async function checkUsage(field: HTMLInputElement, signal: AbortSignal) {
  const identity = field.value.trim()
  field.value = ''
  if (!identity) throw new Error('empty')
  const response = await fetch('/v1/usage', {
    signal, headers: { 'x-api-key': identity }, credentials: 'omit', cache: 'no-store', redirect: 'error',
  })
  if (!response.ok) throw new Error('unavailable')
  const data: unknown = await response.json()
  if (!isSnapshot(data)) throw new Error('invalid')
  return data
}
