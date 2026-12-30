import { QueryClient, type UseQueryOptions } from '@tanstack/react-query'
import type { Output, Params, ReadOperation, Schema } from './http'

export interface Scope {
  subject: string
  authorityRevision: string
  generation: number
}

// The generated parameters already contain the path, filters and cursor.
export type QueryKey<Op extends ReadOperation> =
  Op extends 'publicSite'
    ? readonly ['public', Op]
    : readonly ['private', Scope, Op, Params<Op>]

export type ReadOptions<Op extends ReadOperation> = UseQueryOptions<
  Output<Op>,
  Schema['ApiError'] | Error,
  Output<Op>,
  QueryKey<Op>
>

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: { retry: false, refetchInterval: false },
    // Never queue an offline write for automatic execution after reconnect.
    mutations: { retry: false, networkMode: 'always' },
  },
})
