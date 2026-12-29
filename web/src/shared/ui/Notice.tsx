import type { ReactNode } from 'react'
import type { StatusKind } from './StatusText'

export interface NoticeProps {
  kind: StatusKind
  title: string
  action?: ReactNode
}

export function Notice(_props: NoticeProps) {
  return null
}
