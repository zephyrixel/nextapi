import type { ComponentProps, ReactElement } from 'react'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger,
} from './primitives/dropdown-menu'

export interface MenuItem extends Pick<ComponentProps<typeof DropdownMenuItem>, 'disabled' | 'onSelect'> {
  id: string
  label: string
  unavailableReason?: string
}

export interface ActionMenuProps {
  trigger: ReactElement
  items: readonly MenuItem[]
}

export function ActionMenu({ trigger, items }: ActionMenuProps) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-max max-w-[min(24rem,95vw)]">
        {items.map(({ id, label, unavailableReason, disabled, onSelect }) => (
          <DropdownMenuItem
            key={id}
            textValue={label}
            disabled={disabled || Boolean(unavailableReason)}
            onSelect={onSelect}
            className="grid min-h-touch content-center gap-0 px-3 wrap-anywhere"
          >
            {label}
            {unavailableReason && <span className="text-sm">{unavailableReason}</span>}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
