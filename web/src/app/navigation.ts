import type { RouteObject } from 'react-router'
import type { Action } from '../api/http'
import type { Scope } from '../api/query-client'
import type app from '../locales/zh/app.json'
import type workspace from '../locales/zh/workspace.json'

export type Layout = 'setup' | 'public' | 'user' | 'admin' | 'checkout'
export type PageId = keyof typeof app.pages | keyof typeof workspace.pages
export type Group = keyof typeof workspace.groups
export type Section = keyof typeof workspace.sections
export type Filters = Readonly<Record<string, string | readonly string[]>>
export type Params = Readonly<Record<string, string>>

export interface Navigation {
  group?: Group | 'public'
  parent?: PageId
  visibility?: 'registration' | 'read_orders' | 'read_reviews' | 'reconcile' | 'read_settings'
  placeholder?: boolean
}

export interface RouteSpec {
  id: PageId
  path: string
  handle: Navigation & {
    titleKey: `${'app' | 'workspace'}:pages.${PageId}`
    layout: Layout
    parseSearch: (url: URL) => Filters
    actions: readonly Action[]
  }
  lazy: NonNullable<RouteObject['lazy']>
  ErrorBoundary: NonNullable<RouteObject['ErrorBoundary']>
}

export interface ReturnLocation {
  route: PageId
  params: Params
  filters: Filters
  focusRow?: string
  scrollTop?: number
}

export interface PrivateLoader<T> {
  (scope: Scope, params: Params, filters: Filters, signal: AbortSignal): Promise<T>
}

// A domain must explicitly opt its shareable filters into navigation history.
export function parseSearch(url: URL, allowed: readonly string[] = []): Filters {
  const filters: Record<string, string | string[]> = {}
  for (const key of allowed) {
    const values = url.searchParams.getAll(key)
    if (values.length) filters[key] = values.length === 1 ? values.join('') : values
  }
  return filters
}
