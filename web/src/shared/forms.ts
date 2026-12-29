import type { DeepKeys } from '@tanstack/react-form'

export type EditMode = 'create' | 'edit' | 'copy' | 'batch'
export type Change<T> = { mode: 'unchanged' } | { mode: 'set'; value: T }
export type NullableChange<T> = Change<T> | { mode: 'clear' }

export interface FieldGroup<Draft> {
  id: string
  fields: readonly DeepKeys<Draft>[]
  readonly: boolean
}

export interface SubmittedRow {
  localId: string
  index: number
}

export interface Issues {
  fields: ReadonlyMap<string, readonly string[]>
  summary: readonly string[]
}

export interface FormSpec<View, Draft, Catalog, Scope, Command, Error, Mode extends EditMode = EditMode> {
  toDraft(view: View, capability: Catalog): Draft
  fields(mode: Mode, capability: Catalog, scope: Scope): FieldGroup<Draft>[]
  reconcile(draft: Draft, previous: Catalog, next: Catalog): Draft
  project(base: View, draft: Draft, mode: Mode, capability: Catalog): Command
  mapIssues(errors: readonly Error[], rows: readonly SubmittedRow[]): Issues
}

export type RevisionConflict<View, Draft> = {
  original: View
  current: View
  draft: Draft
  conflictingFields: readonly DeepKeys<Draft>[]
}
