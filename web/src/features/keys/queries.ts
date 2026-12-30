import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { request, type Schema } from '@/api/http'

export function useKey(id: string) {
  return useQuery({
    queryKey: ['getKey', id], gcTime: 0,
    queryFn: async ({ signal }) => {
      const result = await request('getKey', { path: { id } }, signal)
      if (result.kind !== 'success' || result.data.id !== id) throw new Error('unavailable')
      return { value: result.data, tag: result.meta.etag }
    },
  })
}

type Intent =
  | { action: 'create_key'; body: Schema['KeyCreate'] }
  | { action: 'update_key'; id: string; tag: string; body: Schema['KeyPatch'] }
  | { action: 'revoke_key'; id: string; tag: string }

async function send(intent: Intent, operation: string) {
  const header = { 'Idempotency-Key': operation }
  if (intent.action === 'create_key') return request('createKey', { header, body: intent.body })
  const params = { path: { id: intent.id }, header: { ...header, 'If-Match': intent.tag } }
  if (intent.action === 'update_key') return request('updateKey', { ...params, body: intent.body })
  return request('revokeKey', params)
}

async function verify(action: Intent['action'], operation: string) {
  const result = await request('getOperation', { path: { id: operation }, query: { operation: action } })
  return result.kind === 'success' && result.data.status === 'committed' && result.data.operation === action
    ? result.data.resource?.id : undefined
}

export function useKeyCommand(id?: string) {
  const cache = useQueryClient()
  return useMutation({
    gcTime: 0, retry: false,
    mutationFn: async (intent: Intent | { check: string; action: Intent['action'] }) => {
      const operation = 'check' in intent ? intent.check : crypto.randomUUID()
      if (!('check' in intent)) {
        const result = await send(intent, operation)
        if (result.kind === 'success') {
          const created = result.data && 'identity' in result.data ? result.data : undefined
          return { status: 'saved', delivery: created?.delivery, id: created?.identity.id ?? id } as const
        }
        if (result.kind === 'rejected') return { status: 'rejected', error: result.error } as const
      }
      // Recheck the original intent without reissuing it or reconstructing delivery.
      const resource = await verify(intent.action, operation)
      return resource ? { status: 'saved', delivery: undefined, id: resource } as const
        : { status: 'unknown', operation, action: intent.action } as const
    },
    onSuccess: async result => {
      if (result.status === 'saved') await cache.invalidateQueries({ queryKey: ['listKeys'] })
      if (id && result.status !== 'unknown') await cache.invalidateQueries({ queryKey: ['getKey', id] })
    },
  })
}
