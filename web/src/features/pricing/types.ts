import type { Schema } from '../../api/http'

export type PriceDraft = Omit<Schema['PriceCreate'], 'multipliers'> & {
  multipliers: { localId: string; value: string }[]
}

export interface PriceProjection {
  request: Schema['PreviewRequest']
  result: Schema['Preview']
  stale: boolean
}
