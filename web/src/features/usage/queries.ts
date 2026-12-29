import type { Params } from '../../api/http'
import type { ReadOptions, Scope } from '../../api/query-client'

export type Filters = Params<'listUsage'>

export function queryOptions(_scope: Scope, _filters: Filters): ReadOptions<'listUsage'> {
  throw new Error('Not implemented')
}
