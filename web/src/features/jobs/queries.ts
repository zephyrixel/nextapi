import type { Params } from '../../api/http'
import type { ReadOptions, Scope } from '../../api/query-client'

export type Filters = Params<'capabilities'>

export function queryOptions(_scope: Scope, _filters: Filters): ReadOptions<'capabilities'> {
  throw new Error('Not implemented')
}
