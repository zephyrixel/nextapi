import { useQuery } from '@tanstack/react-query'
import { useMatches } from 'react-router'
import { isAdministrator } from '@/api/authority'
import { request, requestError, type Output, type Params, type ReadOperation } from '@/api/http'

export function useMember() {
  const member = useMatches().map(match => match.loaderData).find((data): data is Output<'currentUser'> =>
    !!data && typeof data === 'object' && 'actions' in data && Array.isArray(data.actions))
  const admin = !!member && isAdministrator(member)
  return { member, admin, can: (action: string) => admin || !!member?.delegated_actions?.includes(action) }
}

// SessionBoundary owns the cache. Keep the ETag alongside the representation it describes.
export function useResource<Op extends ReadOperation>(op: Op, params: Params<NoInfer<Op>>, enabled = true) {
  const query = useQuery({
    queryKey: ['admin', op, params], gcTime: 0, enabled,
    queryFn: async ({ signal }) => {
      const result = await request(op, params, signal)
      if (result.kind !== 'success') throw requestError(result)
      return result
    },
  })
  const response = query.isError ? undefined : query.data
  return { ...query, data: response?.data, etag: response?.meta.etag }
}
