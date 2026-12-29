import type { SortingState } from '@tanstack/react-table'

export interface ListState<Filters> {
  filters: Filters
  sort: SortingState
  limit: number
  cursor?: string
}

export interface Page<Row> {
  items: readonly Row[]
  next_cursor: string | null
  as_of: string
}

export type Selection =
  | { kind: 'explicit'; revisions: ReadonlyMap<string, string> }
  | {
      kind: 'snapshot'
      snapshot: string
      count: number
      exclude: ReadonlySet<string>
      expiresAt: string
    }

export type TableState = 'loading' | 'refreshing' | 'ready' | 'empty' | 'error' | 'stale'
