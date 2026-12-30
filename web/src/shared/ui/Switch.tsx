import { useId, type ComponentProps } from 'react'
import { Switch as SwitchControl } from './primitives/switch'

export interface SwitchProps extends Pick<ComponentProps<typeof SwitchControl>, 'disabled' | 'onCheckedChange' | 'onBlur'> {
  label: string
  checked: boolean
}

export function Switch({ label, ...props }: SwitchProps) {
  const id = useId()
  return (
    <div className="inline-flex min-h-touch items-center gap-2">
      <SwitchControl {...props} id={id} />
      <label htmlFor={id}>{label}</label>
    </div>
  )
}
