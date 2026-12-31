import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Output, Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'

const Batch = lazy(() => import('./Capacity'))

interface Props {
  accounts: Schema['AccountView'][]
  selected: ReadonlyMap<string, string>
  limitReached: boolean
  changeFilters: () => void
  clear: () => void
  done: (rows: Output<'changeAccounts'>) => void
}

export function SelectionBar({ accounts, selected, limitReached, changeFilters, clear, done }: Props) {
  const { t } = useTranslation('accounts')
  const [editing, setEditing] = useState(false)
  const count = t('selected', { count: selected.size })
  return <div className="sticky top-0 z-10 flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-card py-1 text-sm xl:top-14">
    <strong className="mr-auto" role="status">{count}</strong>
    <button type="button" className="min-h-touch underline" onClick={clear}>{t('clear')}</button>
    <button type="button" className="min-h-touch underline" onClick={changeFilters}>{t('changeFilters')}</button>
    <Dialog open={editing} onOpenChange={setEditing} title={t('batch')} description={count}
      trigger={<Button intent="primary" label={t('batch')} />}>
      {editing && <Suspense fallback={t('app:loading')}>
        <Batch key={JSON.stringify([...selected])} accounts={accounts} selected={selected} done={done} />
      </Suspense>}
    </Dialog>
    {limitReached && <p role="alert" className="text-destructive">{t('selectionLimit')}</p>}
  </div>
}
