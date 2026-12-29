import * as Radix from '@radix-ui/react-dialog'
import { useRef, type ReactElement, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

export interface DialogProps extends Radix.DialogProps {
  title: string
  description: string
  open: boolean
  onOpenChange: (open: boolean) => void
  trigger?: ReactElement
  children: ReactNode
}

export function Dialog({ title, description, trigger, children, ...root }: DialogProps) {
  const { t } = useTranslation()
  const previous = useRef<HTMLElement | null>(null)
  return (
    <Radix.Root {...root}>
      {trigger && <Radix.Trigger asChild>{trigger}</Radix.Trigger>}
      <Radix.Portal>
        <Radix.Overlay className="fixed inset-0 z-40 bg-black/50" />
        <Radix.Content
          className="fixed top-1/2 left-1/2 z-50 max-h-[90dvh] w-[min(32rem,94vw)] -translate-1/2 overflow-y-auto rounded-overlay bg-panel p-5 shadow-xl"
          onOpenAutoFocus={() => {
            if (!trigger && document.activeElement instanceof HTMLElement) previous.current = document.activeElement
          }}
          onCloseAutoFocus={event => {
            if (!trigger && previous.current?.isConnected) {
              event.preventDefault()
              previous.current.focus()
            }
          }}
        >
          <div className="flex items-center justify-between gap-3">
            <Radix.Title className="text-lg font-semibold wrap-anywhere">{title}</Radix.Title>
            <Radix.Close type="button" aria-label={t('close')} className="size-touch shrink-0 rounded-control text-xl">
              ×
            </Radix.Close>
          </div>
          <Radix.Description className="mb-4 text-secondary">{description}</Radix.Description>
          {children}
        </Radix.Content>
      </Radix.Portal>
    </Radix.Root>
  )
}
