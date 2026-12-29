import type { Schema } from '../../api/http'

export interface Timeline {
  diagnostic: Schema['Diagnostic']
  firstBusinessMs?: number
  firstTextMs?: number
  asOf: string
}

export interface HealthSample {
  source: 'active_probe' | 'passive_traffic'
  successes: number
  observations: number
  from: string
  to: string
  asOf: string
}

export interface Alert {
  id: string
  resourceId: string
  firstAt: string
  latestAt: string
  occurrences: number
  state: 'open' | 'acknowledged' | 'resolved'
}

export interface AuditEntry {
  id: string
  actor: string
  actingFor?: string
  action: string
  target: string
  result: string
  revision: string
  at: string
}
