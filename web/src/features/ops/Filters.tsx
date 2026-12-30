import { useState, useSyncExternalStore, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Sheet, SheetContent, SheetDescription, SheetTitle, SheetTrigger } from '@/shared/ui/primitives/sheet'

const mobile = '(max-width: 47.999rem)'
function subscribe(notify: () => void) {
  const query = window.matchMedia(mobile)
  query.addEventListener('change', notify)
  return () => query.removeEventListener('change', notify)
}

export function Filters({ children, label }: { children: ReactNode; label: string }) {
  const { t } = useTranslation('ops')
  const [open, setOpen] = useState(false)
  const narrow = useSyncExternalStore(subscribe, () => window.matchMedia(mobile).matches, () => false)
  if (!narrow) return children
  return <Sheet open={open} onOpenChange={setOpen}>
    <SheetTrigger asChild><Button intent="secondary" label={t('filter')} /></SheetTrigger>
    <SheetContent className="overflow-y-auto p-4 text-base data-[side=right]:w-full" closeLabel={t('app:close')}>
      <SheetTitle>{t('filter')}</SheetTitle>
      <SheetDescription>{label}</SheetDescription>
      <div onSubmit={() => setOpen(false)}>{children}</div>
    </SheetContent>
  </Sheet>
}
