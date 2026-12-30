import type { Schema } from '@/api/http'

export function validId(id: string | null | undefined): id is string {
  return typeof id === 'string' && /^[1-9]\d{0,18}$/.test(id) && BigInt(id) <= 2n ** 63n - 1n
}

export function validTender(value: Schema['Tender']) {
  return typeof value?.currency === 'string' && /^[A-Z]{3}$/.test(value.currency) &&
    Number.isInteger(value.scale) && value.scale >= 0 && value.scale <= 20 &&
    typeof value.minor_units === 'string' && /^\d+$/.test(value.minor_units)
}

// Keep minor units intact, even beyond Number.MAX_SAFE_INTEGER.
export function formatTender(value: Schema['Tender'], locale: string): string | null {
  if (!validTender(value)) return null
  const { currency, scale, minor_units: minor } = value
  const digits = minor.padStart(scale + 1, '0')
  const whole = scale ? digits.slice(0, -scale) : digits
  return new Intl.NumberFormat(locale, {
    style: 'currency', currency, currencyDisplay: 'code',
    minimumFractionDigits: scale, maximumFractionDigits: scale,
  }).formatToParts(BigInt(whole))
    .map(part => part.type === 'fraction' ? digits.slice(-scale) : part.value)
    .join('')
}

export function refundMinor(amount: string) {
  const match = /^(\d{1,17})(?:\.(\d{1,2}))?$/.exec(amount.trim())
  if (!match) return null
  const [, whole, fraction = ''] = match
  const minor = BigInt(whole + fraction.padEnd(2, '0')).toString()
  return validId(minor) ? minor : null
}

export const paymentStates = {
  pending: 'warning', paid: 'success', cancelled: 'info', expired: 'info', late: 'warning', review: 'warning',
} as const satisfies Record<Schema['OrderStatus'], string>

export const fulfillmentStates = {
  pending: 'warning', paused: 'warning', granted: 'success', failed: 'danger', review: 'warning',
} as const satisfies Record<Schema['FulfillmentStatus'], string>

export function knownOrder(order: Schema['OrderView']) {
  return Object.hasOwn(paymentStates, order.status) && Object.hasOwn(fulfillmentStates, order.fulfillment) &&
    validTender(order.total) && validId(order.total.minor_units)
}

export function canRequestRefund(order: Schema['OrderView']) {
  return knownOrder(order) && (order.status === 'paid' || order.status === 'late') &&
    order.total.currency === 'USD' && order.total.scale === 2
}

export function needsRefresh(order: Schema['OrderView']) {
  return knownOrder(order) && (order.status === 'pending' ||
    (order.status === 'paid' && order.fulfillment === 'pending'))
}
