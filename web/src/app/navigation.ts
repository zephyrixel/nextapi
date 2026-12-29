import type { RouteObject } from 'react-router'
import type { Action } from '../api/http'
import type { Scope } from '../api/query-client'

export type Layout = 'setup' | 'public' | 'user' | 'admin' | 'checkout'
export type Filters = Readonly<Record<string, string | readonly string[]>>
export type Params = Readonly<Record<string, string>>

export interface RouteSpec {
  id: string
  path: string
  handle: {
    layout: Layout
    parseSearch: (url: URL) => Filters
    actions: readonly Action[]
  }
  lazy: NonNullable<RouteObject['lazy']>
  ErrorBoundary: NonNullable<RouteObject['ErrorBoundary']>
}

export interface ReturnLocation {
  route: string
  params: Params
  filters: Filters
  focusRow?: string
  scrollTop?: number
}

export interface PrivateLoader<T> {
  (scope: Scope, params: Params, filters: Filters, signal: AbortSignal): Promise<T>
}

export function parseSearch(_url: URL): Filters {
  throw new Error('Not implemented')
}

export function linkTo(_route: RouteSpec, _params: Params, _filters: Filters): URL {
  throw new Error('Not implemented')
}
