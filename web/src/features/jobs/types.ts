import type { Schema } from '../../api/http'
import type { UploadState } from '../../api/upload'

export type JobState = 'unsubmitted' | 'submitting' | 'accepted' | 'running' | 'completed' | 'cancelled' | 'failed' | 'unknown'
export type BillingState = Schema['BillingStatus']
export type JobAction = 'retrieve' | 'cancel' | 'hide' | 'delete_output'

export interface JobItem {
  id: string
  state: JobState
  billing: BillingState
  amount: Schema['Money'] | null
  settlementId?: string
  outputExpiresAt?: string
  actions: readonly JobAction[]
}

export interface MediaJob {
  id: string
  callId: string
  state: JobState
  upload: UploadState
  billing: BillingState
  items: readonly JobItem[]
  asOf: string
}
