import type { Params } from '../../api/http'
import type { ReadOptions, Scope } from '../../api/query-client'

export type Filters = Params<'diagnoseCall'>

export function queryOptions(_scope: Scope, _filters: Filters): ReadOptions<'diagnoseCall'> {
  throw new Error('Not implemented')
}
