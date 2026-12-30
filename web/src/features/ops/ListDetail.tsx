import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Sheet, SheetContent, SheetTitle } from '@/shared/ui/primitives/sheet'
import { useWidth } from './useWidth'

interface Props {
  title: string
  onClose: () => void
  list: ReactNode
  children: ReactNode
}

// Leave at least 720 px for the table next to a 384 px inspector and its gutter.
export function ListDetail({ title, onClose, list, children }: Props) {
  const { t } = useTranslation('app')
  const [container, width] = useWidth()
  const inline = width >= 1120
  const visible = !!children && width > 0
  const trigger = useRef<HTMLElement | null>(null)
  const panel = useRef<HTMLElement>(null)
  function remember() {
    const active = document.activeElement
    if (active instanceof HTMLElement && active !== document.body) trigger.current = active
  }
  function restore() {
    if (trigger.current?.isConnected) trigger.current.focus()
    else document.querySelector<HTMLElement>('main h1')?.focus()
  }
  useLayoutEffect(() => {
    if (visible && inline) {
      remember()
      panel.current?.focus({ preventScroll: true })
    }
  }, [visible, inline, title])
  return <div ref={container} className="grid min-w-0 items-start gap-4"
    style={{ gridTemplateColumns: inline && visible ? 'minmax(0, 1fr) 24rem' : 'minmax(0, 1fr)' }}>
    <div className="grid min-w-0 grid-cols-1 gap-3">{list}</div>
    {visible && (inline ?
      <aside ref={panel} aria-label={title} tabIndex={-1} className="sticky top-20 grid max-h-[calc(100dvh-6rem)] min-w-0 grid-cols-1 gap-2 overflow-y-auto p-1"
        onKeyDown={event => { if (event.key === 'Escape' && !event.defaultPrevented) { onClose(); restore() } }}>
        <Button intent="secondary" className="justify-self-end" label={t('close')} onClick={() => { onClose(); restore() }} />
        {children}
      </aside> :
      <Sheet open onOpenChange={open => { if (!open) onClose() }}>
        <SheetContent aria-describedby={undefined} className="overflow-y-auto px-3 pt-14 pb-4 text-base wrap-anywhere data-[side=right]:w-full data-[side=right]:sm:max-w-lg"
          closeLabel={t('close')} onOpenAutoFocus={remember} onCloseAutoFocus={event => { event.preventDefault(); restore() }}>
          <SheetTitle className="sr-only">{title}</SheetTitle>
          {children}
        </SheetContent>
      </Sheet>)}
  </div>
}
