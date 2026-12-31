import { useSyncExternalStore, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from './Button'
import { Sheet, SheetContent, SheetDescription, SheetTitle, SheetTrigger } from './primitives/sheet'

const mobile = '(max-width: 47.999rem)'
function subscribe(notify: () => void) {
  const query = window.matchMedia(mobile)
  query.addEventListener('change', notify)
  return () => query.removeEventListener('change', notify)
}

export function useNarrowScreen() {
  return useSyncExternalStore(subscribe, () => window.matchMedia(mobile).matches, () => false)
}

interface Props {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description: string
  children: ReactNode
}

export function FilterSheet({ open, onOpenChange, title, description, children }: Props) {
  const { t } = useTranslation('app')
  return <Sheet open={open} onOpenChange={onOpenChange}>
    <SheetTrigger asChild><Button intent="secondary" label={title} /></SheetTrigger>
    <SheetContent className="overflow-y-auto p-4 text-base data-[side=right]:w-full" closeLabel={t('close')}>
      <SheetTitle>{title}</SheetTitle>
      <SheetDescription>{description}</SheetDescription>
      {children}
    </SheetContent>
  </Sheet>
}
