import type { ReactNode } from 'react'
import { StatusText, type StatusKind } from './StatusText'

export interface NoticeProps {
  kind: StatusKind
  title: string
  action?: ReactNode
}

export function Notice({ kind, title, action }: NoticeProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 rounded-panel border border-subtle bg-panel p-3">
      <div role={kind === 'danger' ? 'alert' : 'status'}>
        <StatusText kind={kind} label={title} />
      </div>
      {action}
    </div>
  )
}
