import { useRef, type ComponentProps, type ReactElement, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import {
  Dialog as DialogRoot, DialogClose, DialogContent, DialogDescription, DialogTitle, DialogTrigger,
} from './primitives/dialog'

export interface DialogProps extends ComponentProps<typeof DialogRoot> {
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
    <DialogRoot {...root}>
      {trigger && <DialogTrigger asChild>{trigger}</DialogTrigger>}
      <DialogContent
        className="max-h-[90dvh] overflow-y-auto p-5 text-base shadow-xl sm:max-w-lg"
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
          <DialogTitle className="text-lg font-semibold wrap-anywhere">{title}</DialogTitle>
          <DialogClose type="button" aria-label={t('close')} className="size-touch shrink-0 rounded-control text-xl">
            ×
          </DialogClose>
        </div>
        <DialogDescription>{description}</DialogDescription>
        {children}
      </DialogContent>
    </DialogRoot>
  )
}
