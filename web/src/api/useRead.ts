import { useQuery } from '@tanstack/react-query'
import { api, type Params, type ReadOperation } from './http'

export function useRead<Op extends ReadOperation>(op: Op, params: Params<NoInfer<Op>>, enabled = true) {
  return useQuery({
    queryKey: [op, params], enabled, gcTime: 0,
    queryFn: ({ signal }) => api(op, params, signal),
  })
}
