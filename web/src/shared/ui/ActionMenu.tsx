import * as Menu from '@radix-ui/react-dropdown-menu'
import type { ReactElement } from 'react'

export interface MenuItem extends Pick<Menu.DropdownMenuItemProps, 'disabled' | 'onSelect'> {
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
    <Menu.Root>
      <Menu.Trigger asChild>{trigger}</Menu.Trigger>
      <Menu.Portal>
        <Menu.Content
          align="end"
          sideOffset={4}
          className="z-50 max-h-(--radix-dropdown-menu-content-available-height) max-w-[min(24rem,95vw)] overflow-auto rounded-panel border border-subtle bg-panel p-1 shadow-lg"
        >
          {items.map(({ id, label, unavailableReason, disabled, onSelect }) => (
            <Menu.Item
              key={id}
              textValue={label}
              disabled={disabled || Boolean(unavailableReason)}
              onSelect={onSelect}
              className="grid min-h-touch content-center rounded-control px-3 py-1 wrap-anywhere data-[highlighted]:bg-action data-[highlighted]:text-on-action data-[disabled]:text-secondary"
            >
              {label}
              {unavailableReason && <span className="text-sm">{unavailableReason}</span>}
            </Menu.Item>
          ))}
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  )
}
