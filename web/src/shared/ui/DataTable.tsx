import type { ColumnDef, OnChangeFn, SortingState } from '@tanstack/react-table'
import type { Selection, TableState } from '../tables'

export interface DataTableProps<Row> {
  caption: string
  columns: ColumnDef<Row>[]
  rows: Row[]
  getRowId: (row: Row) => string
  sort: SortingState
  onSortChange: OnChangeFn<SortingState>
  selection?: Selection
  onSelectionChange?: (selection: Selection) => void
  state: TableState
}

export function DataTable<Row>(_props: DataTableProps<Row>) {
  return null
}
