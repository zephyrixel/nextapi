import type { DialogProps as RootProps } from '@radix-ui/react-dialog'
import type { ReactNode } from 'react'

export interface DialogProps extends RootProps {
  title: string
  description: string
  open: boolean
  onOpenChange: (open: boolean) => void
  children: ReactNode
}

export function Dialog(_props: DialogProps) {
  return null
}
