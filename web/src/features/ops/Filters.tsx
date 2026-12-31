import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { FilterSheet, useNarrowScreen } from '@/shared/ui/FilterSheet'

export function Filters({ children, label }: { children: ReactNode; label: string }) {
  const { t } = useTranslation('ops')
  const [open, setOpen] = useState(false)
  if (!useNarrowScreen()) return children
  return <FilterSheet open={open} onOpenChange={setOpen} title={t('filter')} description={label}>
    <div onSubmit={() => setOpen(false)}>{children}</div>
  </FilterSheet>
}
