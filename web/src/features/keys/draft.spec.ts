import { expect, test } from '@playwright/test'
import type { Schema } from '@/api/http'
import { changes, draft } from './draft'

const current: Schema['KeyView'] = {
  id: '1', revision: '2', label: 'Client', active: true,
  group_ids: ['3'], address_policy: [], expires_at: '2031-01-02T03:04:05.123Z',
  quota: { amount: '9007199254740993.00000001', currency: 'USD' },
}

test('editing a label keeps server precision and omits unchanged fields', () => {
  const form = new FormData()
  form.set('label', ' Updated ')
  form.set('group_ids', '3')
  form.set('address_policy', '')
  form.set('expires_at', '2031-01-02T03:04:05')
  form.set('quota', '9007199254740993.00000001')
  expect(changes(current, draft(form))).toEqual({ label: 'Updated' })
})

test('clearing limits is distinct from setting the exact decimal amount', () => {
  expect(changes(current, { ...current, quota: null, expires_at: null })).toEqual({
    quota: { mode: 'clear' }, expires_at: { mode: 'clear' },
  })
  const quota = { currency: 'USD', amount: '0.00000001' }
  expect(changes(current, { ...current, quota })).toEqual({ quota: { mode: 'set', value: quota } })
})
