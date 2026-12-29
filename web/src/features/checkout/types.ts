import type { Schema } from '../../api/http'

export type CheckoutState =
  | { kind: 'confirm'; product: Schema['OrderCreate']; total: Schema['Tender'] }
  | { kind: 'creating'; operationId: string }
  | { kind: 'awaiting_payment'; order: Schema['OrderView'] & { next_action: Schema['CheckoutAction'] } }
  | { kind: 'returned' | 'verifying'; orderId: string }
  | { kind: 'paid' | 'cancelled' | 'expired' | 'refunding' | 'refunded'; order: Schema['OrderView'] }
  | { kind: 'unknown'; operationId: string; orderId?: string }

export type PaymentMethod = Schema['PaymentMethod']

export interface CheckoutRecovery {
  ownerId: string
  orderId: string
  expiresAt: string
  method: PaymentMethod
}
