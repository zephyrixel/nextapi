import type { Schema } from '../src/api/http'

export const operator: Schema['Me'] = {
  id: '1', authority_revision: '1', display_name: 'Operator', groups: [], actions: ['publish', 'audit'],
}

export function account(id: string, name: string): Schema['AccountView'] {
  return {
    id, name, enabled: true, platform: 'openai', access_mode: 'oauth', configured: true,
    group_ids: [], capacity_id: id, capacity: 1, quota_dimension: 'requests', revision: '1',
  }
}

export function pendingOrder(id: string, total: Schema['Tender']): Schema['OrderView'] {
  return {
    id, total, status: 'pending', fulfillment: 'pending', product_id: 'plus', revision: '1',
    created_at: new Date().toISOString(), expires_at: new Date(Date.now() + 1_800_000).toISOString(),
  }
}

export function paidOrder(order: Schema['OrderView']): Schema['OrderView'] {
  return { ...order, status: 'paid', fulfillment: 'granted', revision: '2', next_action: null }
}
