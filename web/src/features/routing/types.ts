import type { Schema } from '../../api/http'

export type GroupDraft = Schema['GroupCreate'] & {
  fallbackId?: string
  revision?: string
}

export interface ChannelDraft {
  id?: string
  groupId: string
  policyId: string
  rules: RuleDraft[]
  revision?: string
}

export interface RuleDraft {
  localId: string
  match: 'exact' | 'prefix'
  model: string
  endpoint?: string
  mappedModel: string
  platforms: string[]
  priority: number
}

export interface RoutePreview {
  request: Schema['PreviewRequest']
  revision: string
  result?: Schema['Preview']
  stale: boolean
}
