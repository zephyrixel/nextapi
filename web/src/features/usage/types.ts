import type { Schema } from '../../api/http'
import type { StreamState } from '../../api/stream'

export interface UsageFilters {
  from: string
  to: string
  timezone: string
  groupId?: string
  identityId?: string
  model?: string
  status?: Schema['BillingStatus']
}

export interface UsageSummary {
  asOf: string
  total: Schema['Money'] | null
  units: readonly Schema['MeterValue'][]
}

export interface ChatRun {
  mode: 'document' | 'sse'
  model: string
  groupId: string
  transport: StreamState
  call?: Schema['CallView']
}
