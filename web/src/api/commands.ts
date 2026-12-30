import { request, type Result } from './http'

// A timeout or a gateway failure can follow a successful commit.
export function outcomeUnknown(result: Result<unknown>) {
  if (result.kind === 'rejected') return result.status === 408 || result.status >= 500
  return result.kind !== 'success' && result.outcome === 'unknown'
}

export async function readCommit(id: string, operation: string, signal?: AbortSignal) {
  const timeout = AbortSignal.timeout(15_000)
  const result = await request('getOperation', { path: { id }, query: { operation } },
    signal ? AbortSignal.any([signal, timeout]) : timeout)
  if (result.kind !== 'success') return
  const record = result.data
  if (record?.id === id && record.operation === operation && record.status === 'committed') return record
}
