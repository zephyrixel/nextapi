import {
  flexRender, getCoreRowModel, useReactTable,
  type ColumnDef, type OnChangeFn, type Row, type SortingState,
} from '@tanstack/react-table'
import { useTranslation } from 'react-i18next'
import type { Selection, TableState } from '../tables'
import { Table, TableBody, TableHeader, TableRow } from './primitives/table'

type SelectionProps<T> =
  | { selection?: never }
  | {
      selection: Extract<Selection, { kind: 'explicit' }>
      getRowRevision: (row: T) => string
      getRowLabel: (row: T) => string
      onSelectionChange: (selection: Selection) => void
    }
  | {
      selection: Extract<Selection, { kind: 'snapshot' }>
      isInSnapshot: (row: T) => boolean
      getRowLabel: (row: T) => string
      onSelectionChange: (selection: Selection) => void
    }

export type DataTableProps<T> = SelectionProps<T> & {
  caption: string
  columns: ColumnDef<T>[]
  rows: T[]
  getRowId: (row: T) => string
  sort: SortingState
  onSortChange: OnChangeFn<SortingState>
  state: TableState
  filtered?: boolean
}

export function DataTable<T>(props: DataTableProps<T>) {
  const { t } = useTranslation()
  const { caption, columns, rows, getRowId, sort, onSortChange, selection, state } = props
  const table = useReactTable({
    data: rows, columns, getRowId,
    getCoreRowModel: getCoreRowModel(),
    manualSorting: true,
    enableMultiSort: false,
    state: { sorting: sort },
    onSortingChange: onSortChange,
  })
  const headers = table.getHeaderGroups()
  const visible = state === 'ready' || state === 'refreshing' || state === 'stale'
  const page = visible ? table.getRowModel().rows : []

  function eligible(row: Row<T>) {
    return 'getRowRevision' in props || ('isInSnapshot' in props && props.isInSnapshot(row.original))
  }

  function checked(row: Row<T>) {
    if (!selection) return false
    return selection.kind === 'explicit'
      ? selection.revisions.has(row.id)
      : eligible(row) && !selection.exclude.has(row.id)
  }

  function toggle(targets: Row<T>[], selected: boolean) {
    if (!props.selection || state !== 'ready') return
    if ('getRowRevision' in props) {
      const revisions = new Map(props.selection.revisions)
      for (const row of targets) {
        // Selecting the page must never silently refresh a prior revision.
        if (!selected) revisions.delete(row.id)
        else if (!revisions.has(row.id)) revisions.set(row.id, props.getRowRevision(row.original))
      }
      props.onSelectionChange({ kind: 'explicit', revisions })
    } else {
      const exclude = new Set(props.selection.exclude)
      for (const row of targets) {
        if (selected) exclude.delete(row.id)
        else exclude.add(row.id)
      }
      props.onSelectionChange({ ...props.selection, exclude })
    }
  }

  const selectable = page.filter(eligible)
  const selected = selectable.filter(checked).length
  const busy = state === 'loading' || state === 'refreshing'
  const empty = state === 'loading' ? 'loading' : state === 'error' ? 'unavailable' : props.filtered ? 'noMatch' : 'empty'

  return (
    <div className="min-w-0">
      {state === 'refreshing' && <p role="status">{t('refreshing')}</p>}
      {state === 'stale' && <p role="alert">{t('stale')}</p>}
      <Table regionLabel={caption} aria-busy={busy} className="text-left">
        <caption className="py-2 text-left font-semibold">{caption}</caption>
        <TableHeader>
          {headers.map((group, index) => (
            <TableRow key={group.id}>
              {selection && index === 0 && (
                <th rowSpan={headers.length} scope="col" className="px-2">
                  <input
                    type="checkbox"
                    aria-label={t('selectPage')}
                    checked={selected > 0 && selected === selectable.length}
                    ref={node => { if (node) node.indeterminate = selected > 0 && selected < selectable.length }}
                    disabled={state !== 'ready' || !selectable.length}
                    onChange={event => toggle(selectable, event.target.checked)}
                  />
                </th>
              )}
              {group.headers.map(header => {
                const { column } = header
                const order = column.getIsSorted()
                const title = header.isPlaceholder ? null : flexRender(column.columnDef.header, header.getContext())
                return (
                  <th
                    key={header.id}
                    scope={header.colSpan > 1 ? 'colgroup' : 'col'}
                    colSpan={header.colSpan}
                    aria-sort={order === 'asc' ? 'ascending' : order === 'desc' ? 'descending' : undefined}
                    className="h-row px-2"
                  >
                    {!header.isPlaceholder && column.getCanSort() ? (
                      <button type="button" className="min-h-row" onClick={column.getToggleSortingHandler()}>
                        {title} <span aria-hidden="true">{order === 'asc' ? '↑' : order === 'desc' ? '↓' : '↕'}</span>
                      </button>
                    ) : title}
                  </th>
                )
              })}
            </TableRow>
          ))}
        </TableHeader>
        <TableBody>
          {page.map(row => (
            <TableRow key={row.id} data-state={selection && checked(row) ? 'selected' : undefined}>
              {selection && (
                <td className="px-2">
                  <input
                    type="checkbox"
                    aria-label={t('selectRow', { label: props.getRowLabel(row.original), id: row.id })}
                    checked={checked(row)}
                    disabled={state !== 'ready' || !eligible(row)}
                    onChange={event => toggle([row], event.target.checked)}
                  />
                </td>
              )}
              {row.getVisibleCells().map(cell => (
                <td key={cell.id} className="px-2">{flexRender(cell.column.columnDef.cell, cell.getContext())}</td>
              ))}
            </TableRow>
          ))}
        </TableBody>
      </Table>
      {!page.length && state !== 'refreshing' && state !== 'stale' && (
        <p role={state === 'error' ? 'alert' : 'status'} className="px-2 py-4 text-center text-sm">{t(empty)}</p>
      )}
    </div>
  )
}
