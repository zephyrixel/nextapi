export type StatusKind = 'success' | 'info' | 'warning' | 'danger'

export interface StatusTextProps {
  kind: StatusKind
  label: string
  detail?: string
}

const status = {
  success: { symbol: '✓', color: 'text-success' },
  info: { symbol: 'ⓘ', color: 'text-info' },
  warning: { symbol: '⚠', color: 'text-warning' },
  danger: { symbol: '!', color: 'text-danger' },
}

export function StatusText({ kind, label, detail }: StatusTextProps) {
  const { symbol, color } = status[kind]
  return (
    <span className={`inline-flex items-baseline gap-2 ${color}`}>
      <span aria-hidden="true" className="font-bold">{symbol}</span>
      <span>{label}{detail && <span className="block text-sm text-muted-foreground">{detail}</span>}</span>
    </span>
  )
}
