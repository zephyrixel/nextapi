import type { Schema } from '../../api/http'

export interface Offer {
  productId: string
  revision: string
  title: string
  total: Schema['Tender']
  fee: Schema['Tender']
  benefits: readonly string[]
  methods: readonly string[]
  expiresAt: string
}

export interface OrderDetailsView {
  order: Schema['OrderView']
  refundable: Schema['Tender']
  refunds: readonly Schema['OperationView'][]
  actions: readonly ('resume' | 'cancel' | 'request_refund')[]
}
