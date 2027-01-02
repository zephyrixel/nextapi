import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { CellContext, SortingState } from '@tanstack/react-table'
import type { Selection } from '@/shared/tables'
import { DataTable, type DataTableProps } from './DataTable'
import { Button } from './Button'

type Props<T> = Pick<DataTableProps<T>, 'caption' | 'columns' | 'rows' | 'getRowId' | 'filtered'> & {
  getRowLabel?: (row: T) => string
  selection?: Extract<Selection, { kind: 'explicit' }>
  revision?: (row: T) => string
  onSelect?: (revisions: ReadonlyMap<string, string>) => void
  sortBy?: Record<string, (row: T) => string | number>
  pageSize?: number
  more?: { hasNextPage: boolean; isFetching: boolean; fetchNextPage: () => Promise<unknown>; loadAll: () => void }
  refreshing?: boolean
  focusId?: string | undefined
}

function defaultCell<T>({ getValue }: CellContext<T, unknown>) {
  const value = getValue()
  if (value == null) return '—'
  if (typeof value === 'number' || (typeof value === 'string' && /^-?\d+(?:\.\d+)?(?: [A-Z]{3})?$/.test(value))) {
    return <div className="text-right">{String(value)}</div>
  }
  return String(value)
}

export function Records<T>({ selection, getRowLabel, revision, onSelect, sortBy, pageSize, more, refreshing, focusId, ...table }: Props<T>) {
  const { t, i18n } = useTranslation('app')
  const container = useRef<HTMLDivElement>(null)
  const [page, setPage] = useState(() => {
    const position = focusId && pageSize ? table.rows.findIndex(row => table.getRowId(row) === focusId) : -1
    return position >= 0 && pageSize ? Math.floor(position / pageSize) : 0
  })
  useEffect(() => {
    if (!focusId) return
    const link = container.current?.querySelector<HTMLElement>(`[data-focus-id="${CSS.escape(focusId)}"]`)
    const target = link ?? document.querySelector<HTMLElement>('main h1')
    target?.focus()
  }, [focusId])
  const [sort, setSort] = useState<SortingState>([])
  const { rows, columns } = table
  const order = sort[0]
  const key = order && sortBy?.[order.id]
  const ordered = key ? [...rows].sort((a, b) =>
    String(key(a)).localeCompare(String(key(b)), i18n.language, { numeric: true }) * (order?.desc ? -1 : 1)) : rows
  const pages = pageSize ? Math.ceil(rows.length / pageSize) : 1
  const index = Math.max(0, Math.min(page, pages - 1))
  const visible = pageSize ? ordered.slice(index * pageSize, (index + 1) * pageSize) : ordered
  const selectable = selection && getRowLabel && revision && onSelect ? {
    selection, getRowLabel, getRowRevision: revision,
    onSelectionChange: (value: Selection) => { if (value.kind === 'explicit') onSelect(value.revisions) },
  } : {}
  return <div ref={container} className="grid min-w-0 grid-cols-1 gap-3 wrap-anywhere tabular-nums [&_tr]:h-row [&_td]:py-[calc((var(--row-height)-1.5rem)/4)] [&_td]:align-middle [&_th]:font-medium [&_th]:whitespace-nowrap [&_td]:max-w-80">
    <DataTable {...table} {...selectable} rows={visible}
      columns={columns.map(col => ({ ...col, cell: col.cell ?? defaultCell, enableSorting: !!(col.id && sortBy?.[col.id]) }))}
      state={refreshing ? 'refreshing' : 'ready'} sort={sort} onSortChange={next => { if (next.length) more?.loadAll(); setSort(next); setPage(0) }} />
    {(pages > 1 || more?.hasNextPage) && <div className="flex flex-wrap items-center justify-end gap-2">
      <Button intent="secondary" label={t('previous')} disabled={!index} onClick={() => setPage(index - 1)} />
      <span className="text-sm tabular-nums" role="status">{index + 1} / {pages}{more?.hasNextPage && '+'}</span>
      <Button intent="secondary" label={t('nextPage')} disabled={index + 1 >= pages && (!more?.hasNextPage || more.isFetching)}
        onClick={() => {
          if (index + 1 >= pages) void more?.fetchNextPage()
          setPage(index + 1)
        }} />
    </div>}
  </div>
}
