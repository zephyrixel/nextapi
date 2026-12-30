import { QueryCache, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useEffect, useState, type ReactNode } from 'react'
import { replace, useRevalidator, type LoaderFunctionArgs } from 'react-router'
import { HttpError, request, type Output } from '@/api/http'
import { queryClient } from '@/api/query-client'

export type Member = Output<'currentUser'> & { generation: number }

let renewal: Promise<boolean> | undefined
let generation = 0

function refresh() {
  renewal ??= request('refreshSession', {})
    .then(result => {
      if (result.kind !== 'success' || result.data?.step !== 'authenticated') return false
      generation++
      return true
    })
    .finally(() => { renewal = undefined })
  return renewal
}

export async function loadMember({ request: navigation }: LoaderFunctionArgs): Promise<Member> {
  const { signal } = navigation
  let result = await request('currentUser', {}, signal)
  if (result.kind === 'rejected' && result.status === 401 && await refresh()) {
    result = await request('currentUser', {}, signal)
  }
  if (result.kind === 'rejected' && result.status === 401) throw replace('/login')
  if (result.kind !== 'success' || !Array.isArray(result.data?.actions)) throw new Error('Session unavailable')
  return { ...result.data, generation }
}

// Existing feature queries have domain-local keys. A private cache per mounted
// identity keeps those keys and component state isolated across authority changes.
function PrivateCache({ children }: { children: ReactNode }) {
  const { revalidate } = useRevalidator()
  const [client] = useState(() => {
    let checking: Promise<void> | undefined
    const queryCache = new QueryCache({
      onError(error, query) {
        if (!(error instanceof HttpError) || !error.inaccessible) return
        // A failed refetch normally retains the last successful result.
        const hadData = query.state.data !== undefined
        if (hadData) query.setState({ data: undefined, dataUpdatedAt: 0 })
        if (error.status === 401 || (error.status === 403 && hadData)) {
          checking ??= revalidate().finally(() => { checking = undefined })
        }
      },
    })
    return new QueryClient({ queryCache, defaultOptions: queryClient.getDefaultOptions() })
  })
  useEffect(() => () => client.clear(), [client])
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

export function SessionBoundary({ member, children }: { member: Member; children: ReactNode }) {
  return <PrivateCache key={JSON.stringify([member.id, member.authority_revision, member.generation])}>{children}</PrivateCache>
}
