import type { Output, Schema } from './http'
import type { Scope } from './query-client'

export type Session =
  | { state: 'anonymous'; generation: number }
  | { state: 'pending'; generation: number; step: Exclude<Schema['SessionResult'], { step: 'authenticated' }> }
  | { state: 'active'; scope: Scope; user: Schema['Me'] }
  | { state: 'refreshing'; scope: Scope; renewal: Promise<Output<'refreshSession'>> }
  | { state: 'revoked'; generation: number }

export interface SessionBoundary {
  current: Session
  requireSession(signal: AbortSignal): Promise<Scope>
  invalidate(reason: 'logout' | 'switch' | 'revoked' | 'expired'): Promise<void>
}
