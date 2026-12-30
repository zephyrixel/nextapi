import { useQuery, type QueryFunctionContext } from '@tanstack/react-query'
import { request, type Params, type ReadOperation, type Schema } from '@/api/http'
import { needsRefresh, validId } from './order'

export class BillingError extends Error {
  constructor(readonly status: number, readonly issue?: Schema['ApiError']) {
    super(issue?.code ?? 'unavailable')
  }

  get inaccessible() {
    return [401, 403, 404].includes(this.status)
  }
}

export async function readBilling<Op extends ReadOperation>(
  operation: Op, params: Params<NoInfer<Op>>, { client, queryKey, signal }: QueryFunctionContext,
) {
  const result = await request(operation, params, AbortSignal.any([signal, AbortSignal.timeout(20_000)]))
  if (result.kind === 'success') return result.data
  const error = result.kind === 'rejected' ? new BillingError(result.status, result.error) : new BillingError(0)
  // A failed background read normally keeps its previous result. Drop it on lost access.
  if (!signal.aborted && error.inaccessible) client.setQueryData(queryKey, null)
  throw error
}

export const orderKey = (id: string) => ['getOrder', { path: { id } }] as const

export function useOrder(id: string, follow?: boolean) {
  const query = useQuery({
    queryKey: orderKey(id),
    enabled: validId(id),
    queryFn: async context => {
      const order = await readBilling('getOrder', { path: { id } }, context)
      if (order?.id !== id || !order.total) throw new BillingError(404)
      return order
    },
    refetchInterval: ({ state }) => follow && !state.error && state.data && needsRefresh(state.data)
      ? 15_000 : false,
    refetchOnWindowFocus: follow ?? true,
    gcTime: 0,
  })
  return {
    error: query.error, isFetching: query.isFetching, isPending: query.isPending, refetch: query.refetch,
    data: query.error instanceof BillingError && query.error.inaccessible ? undefined : query.data,
  }
}
