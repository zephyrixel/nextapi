import { expect, test } from '@playwright/test'
import { formatTender, refundMinor, validId } from './order'

test('minor units and USD inputs retain every cent beyond floating point precision', () => {
  const minor = refundMinor('90071992547409.93')
  expect(minor).toBe('9007199254740993')
  expect(formatTender({ minor_units: minor ?? '', scale: 2, currency: 'USD' }, 'en'))
    .toContain('90,071,992,547,409.93')
  expect(refundMinor('0.1')).toBe('10')
  for (const value of ['0', '-1', '1.001', '1e2', '92233720368547758.08']) {
    expect(refundMinor(value)).toBeNull()
  }
})

test('payment return only accepts a single positive signed 64-bit identifier', () => {
  expect(validId('9223372036854775807')).toBe(true)
  for (const value of [null, '', '0', '01', '1/2', '9223372036854775808']) {
    expect(validId(value)).toBe(false)
  }
})
