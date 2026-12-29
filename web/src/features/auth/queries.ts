import type { Params } from '../../api/http'
import type { ReadOptions } from '../../api/query-client'

export type Filters = Params<'publicSite'>

export function queryOptions(_filters: Filters): ReadOptions<'publicSite'> {
  throw new Error('Not implemented')
}
