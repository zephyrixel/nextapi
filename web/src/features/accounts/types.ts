import type { Action, Schema } from '../../api/http'
import type { Change, EditMode, FormSpec, NullableChange } from '../../shared/forms'
import type { Selection } from '../../shared/tables'

export interface AccountScope {
  actions: readonly Action[]
  groupIds: readonly string[]
  proxyIds: readonly string[]
}

type SingleMode = Exclude<EditMode, 'batch'>

export type AccountDraft = Omit<Schema['AccountCreate'], 'cost_multiplier'> & {
  cost_multiplier?: string
  revision?: string
  authorization: 'unconfigured' | 'configured' | 'replace' | 'clear'
}

export interface BatchDraft {
  selection: Selection
  proxy: NullableChange<string>
  capacity: Change<number>
  costMultiplier: Change<string>
  enabled: Change<boolean>
  groups: Change<string[]>
  preview?: Schema['BatchPreview']
}

export type AccountCommand = Schema['AccountCreate'] | Schema['AccountPatch']
export type AccountForm = FormSpec<
  Schema['AccountView'] | null, AccountDraft, Schema['CapabilityCatalog'], AccountScope,
  AccountCommand, Schema['FieldError'], SingleMode
>

export interface AccountProjection {
  accountFields: AccountForm['fields']
  toAccountCommand(
    base: Schema['AccountView'] | null,
    draft: AccountDraft,
    catalog: Schema['CapabilityCatalog'],
  ): AccountCommand
}

export type AccountFieldsProps = (
  | { mode: SingleMode; draft: AccountDraft }
  | { mode: 'batch'; draft: BatchDraft }
) & {
  catalog: Schema['CapabilityCatalog']
  scope: AccountScope
}

export type BatchForm = FormSpec<
  null, BatchDraft, Schema['CapabilityCatalog'], AccountScope,
  Schema['BatchPreviewRequest'] | Schema['BatchCommand'], Schema['FieldError'], 'batch'
>

export interface ProxyView {
  id: string
  allowedGroups: readonly string[]
  expiresAt?: string
  quality: 'unknown' | 'healthy' | 'degraded'
  fallback: 'disabled' | 'approved'
}
