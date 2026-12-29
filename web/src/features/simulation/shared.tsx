import { useTranslation } from 'react-i18next'
import { useState, type FormEvent, type ReactNode } from 'react'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'

export const intent = () => ({ 'Idempotency-Key': crypto.randomUUID() })

export function ActionForm({ children, submit, label }: {
  children?: ReactNode
  submit: (data: FormData) => Promise<void>
  label: string
}) {
  const { t } = useTranslation('simulation')
  const [state, setState] = useState<'idle' | 'pending' | 'failed' | 'saved'>('idle')
  const pending = state === 'pending'
  async function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (pending) return
    const data = new FormData(event.currentTarget)
    setState('pending')
    try {
      await submit(data)
      setState('saved')
    } catch { setState('failed') }
  }
  return (
    <form onSubmit={run} aria-busy={pending} onChange={() => setState('idle')}>
      <fieldset disabled={pending} className="flex min-w-0 flex-wrap items-end gap-3">
        {children}
        <Button type="submit" intent="secondary" label={label} busy={pending} />
        {state === 'failed' && <span role="alert" className="text-danger">{t('unknown')}</span>}
        {state === 'saved' && <span role="status" className="text-secondary">{t('save')}</span>}
      </fieldset>
    </form>
  )
}

export function Input({ name, initial, numeric }: { name: string; initial?: string; numeric?: boolean }) {
  const { t } = useTranslation('simulation')
  return <Field label={t(name)} control={<input required className="control" name={name} defaultValue={initial} inputMode={numeric ? 'numeric' : 'text'} />} />
}
