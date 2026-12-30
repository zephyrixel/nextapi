import type { Schema } from '@/api/http'

export type PaymentMethod = Schema['PaymentMethod']
export type PaymentAction = Exclude<Schema['CheckoutAction'], { kind: 'pending' }>
