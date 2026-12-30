import type { ComponentProps } from 'react'

export interface ButtonProps extends Omit<ComponentProps<'button'>, 'children'> {
  label: string
  intent: 'primary' | 'secondary' | 'danger'
  busy?: boolean
}

const styles = {
  primary: 'bg-primary text-primary-foreground enabled:hover:bg-primary-hover',
  secondary: 'border border-transparent bg-muted text-foreground enabled:hover:border-input',
  danger: 'bg-destructive text-destructive-foreground enabled:hover:underline',
}

export function Button({ label, intent, busy, disabled, type = 'button', className = '', ...props }: ButtonProps) {
  return (
    <button
      {...props}
      type={type}
      disabled={busy || disabled}
      aria-busy={busy}
      className={`inline-flex min-h-touch items-center justify-center gap-2 rounded-control px-4 font-medium disabled:opacity-60 ${styles[intent]} ${className}`}
    >
      {busy && <span aria-hidden="true" className="size-4 rounded-full border-2 border-r-transparent motion-safe:animate-spin" />}
      {label}
    </button>
  )
}
