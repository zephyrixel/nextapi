import { useQuery } from '@tanstack/react-query'
import { api } from '../../api/http'

export function useJobs(batch?: string) {
  return useQuery({
    queryKey: ['listImages', batch], gcTime: 0,
    queryFn: ({ signal }) => api('listImages', { query: batch ? { batch } : {} }, signal),
    refetchInterval: q => q.state.data?.some(i => i.status === 'queued' || i.status === 'sending') ? 3000 : false,
  })
}
