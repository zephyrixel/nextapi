import { useEffect, useState } from 'react'
import { useInfiniteQuery, useQuery } from '@tanstack/react-query'
import { useMatches } from 'react-router'
import { isAdministrator } from '@/api/authority'
import { api, request, requestError, type Output, type Params, type ReadOperation } from '@/api/http'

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

// Pickers and local searches need the full set. Browsing fetches another
// cursor only when the table reaches the end of the loaded rows.
type Collections = {
  listAccounts: Output<'listAccounts'>
  listGroups: Output<'listGroups'>
  listReviews: Output<'listReviews'>
}
export function useCollection<Op extends keyof Collections>(op: Op, mode: 'all' | 'browse' | 'search' = 'all', enabled = true) {
  const [expand, loadAll] = useState(false)
  const query = useInfiniteQuery({
    queryKey: ['admin', op, 'pages'], gcTime: 0, enabled,
    initialPageParam: '',
    queryFn: ({ signal, pageParam }) => api<keyof Collections>(op, {
      query: { limit: 100, ...(pageParam && { cursor: pageParam }) },
    }, signal) as Promise<Collections[Op]>,
    getNextPageParam: page => page.next_cursor,
  })
  const { fetchNextPage, hasNextPage, isFetching, isError } = query
  const pages = query.data?.pages
  useEffect(() => {
    if (enabled && (mode !== 'browse' || expand) && hasNextPage && !isFetching && !isError) void fetchNextPage()
  }, [enabled, mode, expand, hasNextPage, isFetching, isError, fetchNextPage, pages])
  // Don't default a picker to the first row while its saved value is on a later page.
  const incomplete = mode === 'all' && hasNextPage
  const first = pages?.[0]
  const data = first && !isError && !incomplete ? {
    as_of: first.as_of,
    items: pages.flatMap<Collections[Op]['items'][number]>(page => page.items),
  } : undefined
  return { ...query, isPending: query.isPending || incomplete, data, loadAll: () => loadAll(true) }
}
