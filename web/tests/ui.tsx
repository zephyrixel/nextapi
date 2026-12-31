import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import type { SortingState } from '@tanstack/react-table'
import { i18n, ready } from '../src/app/i18n'
import type { Selection, TableState } from '../src/shared/tables'
import { ActionMenu } from '../src/shared/ui/ActionMenu'
import { Button } from '../src/shared/ui/Button'
import { DataTable } from '../src/shared/ui/DataTable'
import { Dialog } from '../src/shared/ui/Dialog'
import { Field } from '../src/shared/ui/Field'
import { Notice } from '../src/shared/ui/Notice'
import { Switch } from '../src/shared/ui/Switch'
import '../src/shared/theme/index.css'

const rows = [{ id: 'B' }, { id: 'A' }, { id: 'C' }]
type Item = (typeof rows)[number]

function TableExample() {
  const [sort, setSort] = useState<SortingState>([])
  const [state, setState] = useState<TableState>('ready')
  const [selection, setSelection] = useState<Selection>({
    kind: 'explicit', revisions: new Map([['off-page', '1'], ['A', '2']]),
  })
  const mode = selection.kind === 'explicit'
    ? { selection, getRowRevision: () => '3' }
    : { selection, isInSnapshot: (row: Item) => row.id !== 'C' }

  return (
    <>
      <button onClick={() => setSelection({
        kind: 'snapshot', snapshot: 'initial', count: 2, exclude: new Set(['B']), expiresAt: '2099-01-01',
      })}>Snapshot</button>
      <button onClick={() => setState('stale')}>Stale</button>
      <button onClick={() => setState('error')}>Error</button>
      <button onClick={() => setState('empty')}>Empty</button>
      <output aria-label="Selected">
        {selection.kind === 'explicit' ? JSON.stringify([...selection.revisions]) : selection.count - selection.exclude.size}
      </output>
      <DataTable<Item> getRowLabel={() => 'item'}
        caption="Items" columns={[{ accessorKey: 'id', header: 'Name' }]} rows={rows} getRowId={row => row.id}
        sort={sort} onSortChange={setSort} state={state} {...mode} onSelectionChange={setSelection}
      />
    </>
  )
}

function Controls() {
  const [checked, setChecked] = useState(false)
  const [open, setOpen] = useState(false)
  return (
    <main>
      <Button label="Saving" intent="primary" busy />
      <span id="policy">Policy</span>
      <Field label="Name" hint="Required" error="Too short" required control={<input aria-describedby="policy" />} />
      <Switch label="Enabled" checked={checked} onCheckedChange={setChecked} />
      <Notice kind="danger" title="Failed" action={<button>Retry</button>} />
      <Dialog title="Editor" description="Edit the name" open={open} onOpenChange={setOpen}
        trigger={<Button intent="secondary" label="Open" />}>
        <button>Confirm</button>
      </Dialog>
      <ActionMenu trigger={<Button label="Options" intent="secondary" />} items={[
        { id: 'first', label: 'First' },
        { id: 'second', label: 'Second', unavailableReason: 'Unavailable' },
        { id: 'last', label: 'Last', onSelect: () => setChecked(true) },
      ]} />
      <TableExample />
    </main>
  )
}

await ready
await i18n.changeLanguage(new URLSearchParams(location.search).get('lang') ?? 'en')
createRoot(document.getElementById('root')!).render(<Controls />)
