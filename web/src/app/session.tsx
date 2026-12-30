import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useEffect, useState, type ReactNode } from 'react'
import { replace, type LoaderFunctionArgs } from 'react-router'
import { request, type Output } from '@/api/http'
import { queryClient } from '@/api/query-client'

export type Member = Output<'currentUser'>

let renewal: Promise<boolean> | undefined

function refresh() {
  renewal ??= request('refreshSession', {})
    .then(result => result.kind === 'success' && result.data.step === 'authenticated')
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
  return result.data
}

// Existing feature queries have domain-local keys. A private cache per mounted
// identity keeps those keys and component state isolated across authority changes.
function PrivateCache({ children }: { children: ReactNode }) {
  const [client] = useState(() => new QueryClient({ defaultOptions: queryClient.getDefaultOptions() }))
  useEffect(() => () => client.clear(), [client])
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

export function SessionBoundary({ member, children }: { member: Member; children: ReactNode }) {
  return <PrivateCache key={JSON.stringify([member.id, member.authority_revision])}>{children}</PrivateCache>
}
