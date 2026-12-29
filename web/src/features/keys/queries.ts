import type { Params } from '../../api/http'
import type { ReadOptions, Scope } from '../../api/query-client'

export type Filters = Params<'listKeys'>

export function queryOptions(_scope: Scope, _filters: Filters): ReadOptions<'listKeys'> {
  throw new Error('Not implemented')
}
