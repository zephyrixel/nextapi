import * as Radix from '@radix-ui/react-switch'
import { useId } from 'react'

export interface SwitchProps extends Pick<Radix.SwitchProps, 'disabled' | 'onCheckedChange' | 'onBlur'> {
  label: string
  checked: boolean
}

export function Switch({ label, ...props }: SwitchProps) {
  const id = useId()
  return (
    <div className="inline-flex min-h-touch items-center gap-2">
      <Radix.Root
        {...props}
        id={id}
        className="flex h-6 w-11 items-center rounded-full bg-control p-0.5 data-[state=checked]:bg-action disabled:opacity-60"
      >
        <Radix.Thumb className="size-5 rounded-full bg-panel motion-safe:transition-transform data-[state=checked]:translate-x-5" />
      </Radix.Root>
      <label htmlFor={id}>{label}</label>
    </div>
  )
}
