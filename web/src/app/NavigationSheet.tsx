import { useRef, type ReactNode, type RefObject } from 'react'
import { useTranslation } from 'react-i18next'
import { Sheet, SheetContent, SheetHeader, SheetTitle } from '@/shared/ui/primitives/sheet'

interface Props {
  children: ReactNode
  trigger: RefObject<HTMLButtonElement | null>
  onClose: () => void
}

export default function NavigationSheet({ children, trigger, onClose }: Props) {
  const { t } = useTranslation()
  const dismissed = useRef(false)
  return (
    <Sheet open onOpenChange={open => {
      if (!open) {
        dismissed.current = true
        onClose()
      }
    }}>
      <SheetContent
        side="left"
        className="gap-0"
        aria-describedby={undefined}
        closeLabel={t('close')}
        onOpenAutoFocus={event => {
          const current = event.target instanceof HTMLElement && event.target.querySelector<HTMLElement>('nav a[aria-current], nav a[data-active]')
          if (current) {
            event.preventDefault()
            current.focus({ preventScroll: true })
          }
        }}
        onCloseAutoFocus={event => {
          event.preventDefault()
          if (dismissed.current) trigger.current?.focus()
        }}
      >
        <SheetHeader className="min-h-14 justify-center border-b pr-14">
          <SheetTitle>{t('navigation')}</SheetTitle>
        </SheetHeader>
        <div className="min-h-0 overflow-y-auto overscroll-contain p-3">{children}</div>
      </SheetContent>
    </Sheet>
  )
}
