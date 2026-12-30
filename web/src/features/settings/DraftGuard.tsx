import { createContext, useContext, useState, type ReactNode } from 'react'
import { useBeforeUnload, useBlocker } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'

interface Draft {
  setDirty: (dirty: boolean) => void
  leave: (proceed: () => void) => void
}

const DraftContext = createContext<Draft | null>(null)

export function useDraft() {
  const context = useContext(DraftContext)
  if (!context) throw new Error('DraftGuard')
  return context
}

export function DraftGuard({ children }: { children: ReactNode }) {
  const { t } = useTranslation('settings')
  const [dirty, setDirty] = useState(false)
  const [next, setNext] = useState<() => void>()
  const blocker = useBlocker(dirty)
  useBeforeUnload(event => {
    if (dirty) { event.preventDefault(); event.returnValue = true }
  })
  function leave(proceed: () => void) {
    if (dirty) setNext(() => proceed)
    else proceed()
  }
  function cancel() {
    setNext(undefined)
    if (blocker.state === 'blocked') blocker.reset()
  }
  return <DraftContext.Provider value={{ setDirty, leave }}>
    {children}
    <Dialog open={!!next || blocker.state === 'blocked'} onOpenChange={open => { if (!open) cancel() }}
      title={t('unsaved')} description={t('discardHint')}>
      <div className="flex flex-wrap justify-end gap-2">
        <Button label={t('stay')} intent="secondary" autoFocus onClick={cancel} />
        <Button label={t('discard')} intent="danger" onClick={() => {
          setDirty(false)
          setNext(undefined)
          if (blocker.state === 'blocked') blocker.proceed()
          else next?.()
        }} />
      </div>
    </Dialog>
  </DraftContext.Provider>
}
