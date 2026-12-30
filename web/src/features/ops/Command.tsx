import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { request, type Operation, type Output, type Params, type ReadOperation, type Schema } from '@/api/http'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'

type Write = Exclude<Operation, ReadOperation>
type Header = { 'Idempotency-Key': string }

interface Props<Op extends Write> {
  op: Op
  label: string
  params: (form: FormData, header: Header) => Params<NoInfer<Op>> | null
  children?: ReactNode
  confirm?: string | ((form: FormData) => string)
  danger?: boolean
  repeatable?: boolean
  successLabel?: string
  disabled?: boolean
  invalidate?: ReadOperation[]
  action?: string
  onDone?: (value: Output<Op>) => void
  onConflict?: () => void
  onEdit?: () => void
}

// Freeze a validated intent before opening confirmation. Only explicit submit starts a write.
export function Command<Op extends Write>({ op, params, children, label, confirm, disabled, danger, repeatable, successLabel,
  invalidate = [], action, onDone, onConflict, onEdit }: Props<Op>) {
  const { t } = useTranslation('ops')
  const cache = useQueryClient()
  const form = useRef<HTMLFormElement>(null)
  const summaryId = useId()
  const summary = useRef<HTMLDivElement>(null)
  const [review, setReview] = useState<{ input: Params<Op>; message: string }>()
  const [invalid, setInvalid] = useState(false)
  const [checking, setChecking] = useState(false)
  const refresh = () => Promise.all(invalidate.map(key => cache.invalidateQueries({ queryKey: ['admin', key] })))
  const command = useMutation({
    gcTime: 0, retry: false, networkMode: 'always',
    mutationFn: async (input: Params<Op>) => {
      const result = await request(op, input)
      if (result.kind === 'success') {
        onDone?.(result.data)
        await refresh()
        return { kind: 'saved' } as const
      }
      if (result.kind === 'rejected') {
        const code = result.error.code
        if (result.status === 403 || code === 'conflict' || code === 'revision_mismatch' || code === 'precondition_required') {
          onConflict?.()
          await refresh()
        }
        return result
      }
      const id = input.header && 'Idempotency-Key' in input.header ? input.header['Idempotency-Key'] : undefined
      if (result.outcome === 'unknown' && action && id) {
        setChecking(true)
        const check = await request('getOperation', { path: { id }, query: { operation: action } })
        setChecking(false)
        if (check.kind === 'success' && check.data.status === 'committed' && check.data.id === id && check.data.operation === action) {
          await refresh()
          return { kind: 'saved' } as const
        }
      }
      return result
    },
  })
  const result = command.data
  const error = result?.kind === 'rejected' ? result.error : undefined
  const saved = result?.kind === 'saved'
  const locked = saved && !repeatable
  const uncertain = command.isError || (!!result && 'outcome' in result && result.outcome === 'unknown')
  const failed = invalid || uncertain || (!!result && !saved)
  useEffect(() => {
    if (failed) summary.current?.focus()
    const fields = new Map<HTMLElement, string | null>()
    for (const issue of error?.field_errors ?? []) {
      const field = findField(form.current, issue)
      if (!field || fields.has(field)) continue
      const description = field.getAttribute('aria-describedby')
      fields.set(field, description)
      field.setAttribute('aria-invalid', 'true')
      field.setAttribute('aria-describedby', [description, summaryId].filter(Boolean).join(' '))
    }
    return () => fields.forEach((description, field) => {
      field.removeAttribute('aria-invalid')
      if (description) field.setAttribute('aria-describedby', description)
      else field.removeAttribute('aria-describedby')
    })
  }, [failed, error, summaryId])
  const busy = command.isPending
  const code = error?.code
  const message = uncertain ? 'uncertain' : code === 'unavailable' || code === 'upstream' || code === 'timeout' ? 'app:unavailable' : code === 'revision_mismatch' || code === 'precondition_required' || code === 'conflict'
    ? 'conflict' : code === 'forbidden' || code === 'not_found' ? 'inaccessible' : invalid || error ? 'invalid' : 'app:unavailable'
  return <>
    <form ref={form} className="grid min-w-0 grid-cols-1 gap-3" onChange={() => {
      if (uncertain || busy) return
      setInvalid(false)
      command.reset()
      onEdit?.()
    }} onKeyDown={event => {
      if (event.key === 'Enter' && event.nativeEvent.isComposing) event.preventDefault()
    }} onSubmit={event => {
      event.preventDefault()
      if (disabled || busy || locked || uncertain || review) return
      const data = new FormData(event.currentTarget)
      const input = params(data, { 'Idempotency-Key': crypto.randomUUID() })
      if (!input) { setInvalid(true); return }
      setInvalid(false)
      if (confirm) setReview({ input, message: typeof confirm === 'string' ? confirm : confirm(data) })
      else command.mutate(input)
    }}>
      {failed && <div role="alert" id={summaryId} ref={summary} tabIndex={-1} className="grid gap-1 text-sm text-destructive wrap-anywhere">
        <p>{t(message)}</p>
        {error?.retry_after_ms != null && <p>{t('tryLater', { seconds: Math.ceil(error.retry_after_ms / 1000) })}</p>}
        {error?.field_errors?.map((issue, index) => <button key={index} type="button" className="min-h-row text-left underline"
          onClick={() => findField(form.current, issue)?.focus()}>
          {issue.row_id} {t('failedField', { field: issue.field })} · {issue.code}
        </button>)}
        {uncertain && action && command.variables?.header && 'Idempotency-Key' in command.variables.header &&
          <p>{t('operationId')} <code>{command.variables.header['Idempotency-Key']}</code></p>}
        {error?.request_id && <p>{t('idLabel')} <code>{error.request_id}</code></p>}
        {uncertain && <Button intent="secondary" label={t('reload')} onClick={() => { if (invalidate.length) void refresh(); else window.location.reload() }} />}
      </div>}
      {children && <fieldset className="grid min-w-0 grid-cols-1 gap-3" disabled={busy || uncertain}>{children}</fieldset>}
      <Button type="submit" className="justify-self-start" intent={danger ? 'danger' : 'primary'}
        label={label} busy={busy} disabled={disabled || locked || uncertain} />
      {checking && <p role="status">{t('checking')}</p>}
      {saved && <p role="status" className="text-success">{successLabel ?? t('app:saved')}</p>}
    </form>
    {review && <Dialog title={t('verify')} description={review.message} open onOpenChange={open => { if (!open) setReview(undefined) }}>
      <div className="flex flex-wrap justify-end gap-2">
        <Button intent="secondary" autoFocus label={t('cancel')} onClick={() => setReview(undefined)} />
        <Button intent={danger ? 'danger' : 'primary'} label={label} disabled={disabled || busy}
          onClick={() => { command.mutate(review.input); setReview(undefined) }} />
      </div>
    </Dialog>}
  </>
}

function findField(form: HTMLFormElement | null, issue: Schema['FieldError']) {
  const row = issue.row_id && form?.querySelector(`[data-row-id="${CSS.escape(issue.row_id)}"]`)
  return (row || form)?.querySelector<HTMLElement>(`[name="${CSS.escape(issue.field)}"]`)
}
