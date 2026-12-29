import type { Params } from '../../api/http'
import type { ReadOptions, Scope } from '../../api/query-client'

export type Filters = Params<'getSettings'>

export function queryOptions(_scope: Scope, _filters: Filters): ReadOptions<'getSettings'> {
  throw new Error('Not implemented')
}
