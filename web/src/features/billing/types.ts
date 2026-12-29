import type { Schema } from '../../api/http'

export interface Reconciliation {
  opening: Schema['Money']
  movements: readonly Schema['Money'][]
  closing: Schema['Money']
  held: Schema['Money']
  pending: readonly Schema['Review'][]
  asOf: string
}

export interface RefundPlan {
  order: Schema['OrderView']
  request: Schema['RefundApproval']
  remaining: Schema['Tender']
  frozenBenefits: readonly string[]
  recoverable: readonly Schema['Money'][]
  manualDecisionRequired: boolean
}

export type FundingAction =
  | { kind: 'adjust'; command: Schema['Adjustment'] }
  | { kind: 'resolve'; command: Schema['ReviewDecision'] }
  | { kind: 'refund'; command: Schema['RefundApproval'] }
  | { kind: 'fulfill'; orderId: string }
