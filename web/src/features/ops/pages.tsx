import { lazy } from 'react'

export { AuditLog } from './AuditLog'
export { Operations } from './Operations'
export { UsageExplorer } from './Traffic'
export { CallTimeline } from './Timeline'
export { AlertInbox } from './Alerts'

export const ChannelHealth = lazy(() => import('../accounts').then(({ HealthWorkspace }) => ({ default: HealthWorkspace })))
