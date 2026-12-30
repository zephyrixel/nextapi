import { useIntegrations } from '../../api/integrations'
import { Connected } from './Connected'
import { lazy, Suspense, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { ColumnDef } from '@tanstack/react-table'
import type { Selection } from '../../shared/tables'
import { Button } from '../../shared/ui/Button'
import { DataTable } from '../../shared/ui/DataTable'
import { Field } from '../../shared/ui/Field'
import { StatusText } from '../../shared/ui/StatusText'

const Editor = lazy(() => import('./Editor'))
const pageSize = 4

export interface Account {
  id: string
  name: string
  revision: number
  capacity: number
  paused: boolean
}

const sample: Account[] = Array.from({ length: 12 }, (_, index) => ({
  id: String(index + 1),
  name: `Pool ${String(index + 1).padStart(2, '0')}`,
  revision: 1,
  capacity: 8 * ((index % 4) + 1),
  paused: index % 5 === 4,
}))

type Explicit = Extract<Selection, { kind: 'explicit' }>
const empty: Explicit = { kind: 'explicit', revisions: new Map() }
const revision = (row: Account) => String(row.revision)

export function AccountList() {
  const options = useIntegrations()
  if (options.isPending) return null
  return options.data?.enabled ? <Connected /> : <SampleAccounts />
}

function SampleAccounts() {
  const { t } = useTranslation('accounts')
  const [rows, setRows] = useState(sample)
  const [selection, setSelection] = useState(empty)
  const [query, setQuery] = useState('')
  const [page, setPage] = useState(1)
  const [editing, setEditing] = useState<Account | 'batch'>()
  const [updated, setUpdated] = useState(0)
  const filtered = rows.filter((row) => row.name.toLowerCase().includes(query.toLowerCase().trim()))
  const pages = Math.max(1, Math.ceil(filtered.length / pageSize))
  const count = selection.revisions.size
  const columns = useMemo<ColumnDef<Account>[]>(
    () => [
      { header: t('name'), accessorKey: 'name', enableSorting: false },
      {
        header: t('state'),
        cell: ({ row: { original } }) =>
          original.paused ? (
            <StatusText kind="warning" label={t('paused')} />
          ) : (
            <StatusText kind="success" label={t('active')} />
          ),
      },
      {
        header: t('capacity'),
        cell: ({ row }) => <div className="text-right tabular-nums">{row.original.capacity}</div>,
      },
      {
        header: t('actions'),
        cell: ({ row: { original } }) => (
          <Button
            intent="secondary"
            label={t('edit')}
            aria-label={t('editName', { name: original.name })}
            disabled={original.paused}
            onClick={() => setEditing(original)}
          />
        ),
      },
    ],
    [t],
  )
  return (
    <div className="grid min-w-0 gap-5">
      <div>
        <h1 className="page-title">{t('title')}</h1>
        <p className="text-sm text-secondary">{t('summary', { count: rows.length })}</p>
      </div>
      <section className="panel grid min-w-0 grid-cols-1 gap-4">
        <div className="flex flex-wrap items-end gap-3">
          <div className="mr-auto w-full max-w-sm">
            <Field
              label={t('search')}
              control={
                <input
                  type="search"
                  className="control"
                  value={query}
                  onChange={(event) => {
                    setQuery(event.target.value)
                    setSelection(empty)
                    setPage(1)
                  }}
                />
              }
            />
          </div>
          {count > 0 && <Button intent="secondary" label={t('clear')} onClick={() => setSelection(empty)} />}
          <Button
            intent="primary"
            label={t('preview', { count })}
            disabled={!count}
            onClick={() => setEditing('batch')}
          />
        </div>
        <div role="status">{updated > 0 && t('affected', { count: updated })}</div>
        <DataTable
          caption={t('title')}
          columns={columns}
          rows={filtered.slice((page - 1) * pageSize, page * pageSize)}
          getRowId={(row) => row.id}
          sort={[]}
          onSortChange={() => {}}
          state={filtered.length ? 'ready' : 'empty'}
          selection={selection}
          getRowRevision={revision}
          onSelectionChange={(next) => {
            if (next.kind === 'explicit') setSelection(next)
          }}
        />
        <nav className="flex flex-wrap items-center justify-end gap-3 border-t border-subtle pt-4">
          <span className="mr-auto text-sm text-secondary" aria-live="polite">
            {t('page', { page, pages })}
          </span>
          <Button label={t('prev')} intent="secondary" disabled={page === 1} onClick={() => setPage(page - 1)} />
          <Button
            label={t('next')}
            intent="secondary"
            disabled={page === pages}
            onClick={() => setPage(page + 1)}
          />
        </nav>
      </section>
      {editing && (
        <Suspense fallback={<p role="status">{t('loading', { ns: 'app' })}</p>}>
          <Editor
            single={editing !== 'batch'}
            rows={editing === 'batch' ? rows.filter((row) => selection.revisions.has(row.id)) : [editing]}
            revisions={editing === 'batch' ? selection.revisions : new Map([[editing.id, revision(editing)]])}
            close={() => setEditing(undefined)}
            apply={(ids, capacity) => {
              setRows(
                rows.map((row) => (ids.has(row.id) ? { ...row, capacity, revision: row.revision + 1 } : row)),
              )
              if (editing === 'batch') {
                setSelection({
                  kind: 'explicit',
                  revisions: new Map([...selection.revisions].filter(([id]) => !ids.has(id))),
                })
              }
              setUpdated(ids.size)
              setEditing(undefined)
            }}
          />
        </Suspense>
      )}
    </div>
  )
}

export function ProxyList() {
  return null
}
