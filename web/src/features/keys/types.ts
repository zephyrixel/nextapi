import type { Schema } from '../../api/http'
import type { EditMode } from '../../shared/forms'

export type KeyDraft = Schema['KeyCreate'] & {
  mode: EditMode
  revision?: string
}

export type DeliveryState = 'not_created' | 'available_once' | 'dismissed' | 'lost'

export interface AccessProjection {
  identity: Schema['KeyView']
  groups: readonly Schema['GroupView'][]
  capabilities: Schema['CapabilityCatalog']
  delivery: DeliveryState
}
