import type { DropdownMenuItemProps } from '@radix-ui/react-dropdown-menu'
import type { ReactElement } from 'react'

export interface MenuItem extends Pick<DropdownMenuItemProps, 'disabled' | 'onSelect'> {
  id: string
  label: string
  unavailableReason?: string
}

export interface ActionMenuProps {
  trigger: ReactElement
  items: readonly MenuItem[]
}

export function ActionMenu(_props: ActionMenuProps) {
  return null
}
