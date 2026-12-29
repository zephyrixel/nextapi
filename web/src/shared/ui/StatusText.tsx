export type StatusKind = 'success' | 'info' | 'warning' | 'danger'

export interface StatusTextProps {
  kind: StatusKind
  label: string
  detail?: string
}

export function StatusText(_props: StatusTextProps) {
  return null
}
