import { useMutation, useQuery } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api, request, type Schema } from '@/api/http'
import type { JobItem } from './types'

export function pending(item: JobItem) {
  return item.status === 'queued' || item.status === 'sending'
}

export function useJobs(batch?: string) {
  return useQuery({
    queryKey: ['listImages', batch], gcTime: 0,
    queryFn: ({ signal }) => api('listImages', { query: batch ? { batch } : {} }, signal),
    refetchInterval: query => !query.state.error && query.state.data?.some(pending) ? 3000 : false,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: 'always',
  })
}

export function useSubmitBatch() {
  const navigate = useNavigate()
  return useMutation({
    gcTime: 0, retry: false,
    mutationFn: async (input: Schema['BatchCreate'] | { check: string }) => {
      const id = 'check' in input ? input.check : crypto.randomUUID()
      if (!('check' in input)) {
        const result = await request('createImages', { body: input, header: { 'Idempotency-Key': id } })
        if (result.kind === 'success') return { batch: result.data.id }
        if (result.kind === 'rejected') return { error: result.error }
      }
      const record = await request('getOperation', { path: { id }, query: { operation: 'generate_image' } })
      if (record.kind === 'success' && record.data.status === 'committed' && record.data.resource?.id) {
        return { batch: record.data.resource.id }
      }
      return { check: id }
    },
    onSuccess: result => {
      if (result.batch) void navigate('/jobs/' + encodeURIComponent(result.batch), { replace: true })
    },
  })
}
