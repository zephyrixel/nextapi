import { expect, test } from '@playwright/test'
import type { Schema } from '@/api/http'
import { nextStep } from './channel'

const order: Schema['OrderView'] = {
  id: '1', revision: '1', product_id: 'credit', status: 'pending', fulfillment: 'pending',
  created_at: '2026-01-01T00:00:00Z', expires_at: '2026-01-01T00:30:00Z',
  total: { currency: 'USD', scale: 2, minor_units: '100' },
  next_action: { kind: 'wechat_authorization' },
}

test('only live, pending orders expose a supported payment action', () => {
  expect(nextStep(order, 10)).toEqual(order.next_action)
  expect(nextStep(order, 0)).toBe('elapsed')
  expect(nextStep({ ...order, next_action: null }, 10)).toBe('preparing')
  expect(nextStep({ ...order, next_action: { kind: 'pending' } }, 10)).toBe('preparing')
  expect(nextStep({ ...order, fulfillment: 'granted' }, 10)).toBe('unknown')
  for (const status of ['paid', 'cancelled', 'expired', 'late', 'review'] as const) {
    expect(nextStep({ ...order, status }, 10)).toBe('closed')
  }
})
