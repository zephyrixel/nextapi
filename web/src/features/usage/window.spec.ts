import { expect, test } from '@playwright/test'
import { callFilters, historyLink, weekEnding } from './window'

test('UTC range includes six complete days and preserves the exact cutoff', () => {
  const to = '2024-03-01T00:00:01.123456Z'
  const range = weekEnding(to)
  expect(range.days).toHaveLength(7)
  expect(range.days[5]).toBe('2024-02-29')
  expect(range.from).toBe('2024-02-24T00:00:00.000Z')
  expect(range.to).toBe(to)
})

test('only supported usage filters survive a round trip', () => {
  const value = callFilters(new URLSearchParams('status=waiting&group_id=3&cursor=older&limit=101&model=a%2Fb'))
  expect(value).toEqual({ status: 'waiting', group_id: '3', model: 'a/b' })
  expect(callFilters(new URLSearchParams(historyLink(value).split('?')[1]))).toEqual(value)
  expect(callFilters(new URLSearchParams('status=held&from=invalid'))).toEqual({})
})
