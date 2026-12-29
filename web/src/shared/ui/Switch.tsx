import type { SwitchProps as RootProps } from '@radix-ui/react-switch'

export interface SwitchProps extends Pick<RootProps, 'disabled' | 'onCheckedChange' | 'onBlur'> {
  label: string
  checked: boolean
}

export function Switch(_props: SwitchProps) {
  return null
}
