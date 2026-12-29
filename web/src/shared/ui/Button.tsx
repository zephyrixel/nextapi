import type { ComponentProps } from 'react'

export interface ButtonProps extends Omit<ComponentProps<'button'>, 'children'> {
  label: string
  intent: 'primary' | 'secondary' | 'danger'
  busy?: boolean
}

export function Button(_props: ButtonProps) {
  return null
}
